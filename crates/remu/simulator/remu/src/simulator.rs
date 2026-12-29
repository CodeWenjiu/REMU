use remu_isa::isa::{
    IsaDef,
    reg::{IntoAllUsize, RegAccess},
};
use std::collections::HashMap;

use remu_state::reg::riscv::RiscvReg;
use remu_state::{State, StateCmd, StateError};
use remu_types::{DifftestGroup, DifftestMismatchItem, DifftestRegGroup, TracerDyn};

use remu_simulator::{
    BreakpointErrorKind, CpuOption, FpTrace, Retirement, SimulatorCore, SimulatorDut,
    SimulatorInnerError, SimulatorPolicy, SimulatorRef, from_state_error,
};

use crate::icache::Icache;
use crate::riscv::{DecodedInst, decode};
use remu_isa::WordOps;
use remu_state::StatePolicy;

const ICACHE_SIZE: usize = 1 << 16;

/// RISC-V 32-bit ebreak encoding (imm[11]=1, opcode=system).
const EBREAK_INST: u32 = 0x0010_0073;

/// Breakpoint state machine: IDLE = stop on ebreak, Active = execute original instruction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum BreakpointState {
    /// Default. When ebreak is hit, execution stops (breakpoint hit).
    #[default]
    Idle,
    /// Single-stepping over a breakpoint: when ebreak is hit, execute the original instruction.
    Active,
}

pub(crate) trait Observer {
    const NEEDS_WORD: bool = false;
    fn instruction(&mut self, _pc: u32, _inst: u32) {}
    fn trap(&mut self, _cause: u32) {}
    fn gpr(&mut self, _rd: u8, _value: u64) {}
    fn fp(&mut self, _trace: FpTrace) {}
}

impl Observer for () {}

#[derive(Default)]
struct Count {
    trapped: bool,
}

impl Observer for Count {
    fn trap(&mut self, _: u32) {
        self.trapped = true;
    }
}

impl Observer for Retirement {
    const NEEDS_WORD: bool = true;
    fn instruction(&mut self, pc: u32, inst: u32) {
        self.pc = pc;
        self.inst = inst;
    }
    fn trap(&mut self, cause: u32) {
        self.trap = Some(cause);
    }
    fn gpr(&mut self, rd: u8, value: u64) {
        if rd != 0 {
            self.gpr = Some((rd, value));
        }
    }
    fn fp(&mut self, trace: FpTrace) {
        self.fp = Some(trace);
    }
}

/// Execution context for decode+execute: provides state, icache flush, and the
/// `ebreak` hook that lets the instruction layer report it without knowing the
/// simulator's breakpoint policy.
pub(crate) trait ExecuteContext<P: StatePolicy> {
    fn state_mut(&mut self) -> &mut State<P>;
    fn observer(&mut self) -> &mut impl Observer;

    #[inline(always)]
    fn write_gpr(&mut self, rd: u8, value: <P::ISA as IsaDef>::XLEN) {
        self.state_mut().reg.gpr.raw_write(rd.into(), value);
        self.observer().gpr(rd, value.to_u64());
    }

    #[inline]
    fn flush_icache(&mut self) {}

    /// Called when ebreak is executed. Default: stop (breakpoint hit).
    /// On success returns the new PC (the breakpointed instruction ran).
    fn on_ebreak(
        &mut self,
        pc: <P::ISA as remu_isa::isa::IsaDef>::XLEN,
    ) -> Result<<P::ISA as remu_isa::isa::IsaDef>::XLEN, StateError> {
        Err(StateError::BreakpointHit(pc.to_u32()))
    }
}

pub struct SimulatorRemu<P: SimulatorPolicy, const IS_DUT: bool> {
    state: State<P>,
    tracer: TracerDyn,
    icache: Icache<ICACHE_SIZE>,
    /// Breakpoint PC -> original instruction (only used when IS_DUT).
    breakpoints: HashMap<u32, u32>,
    /// When IDLE, ebreak stops; when Active, ebreak runs the original instruction (only used when IS_DUT).
    breakpoint_state: BreakpointState,
}

struct Execution<'a, P: SimulatorPolicy, const IS_DUT: bool, O> {
    sim: &'a mut SimulatorRemu<P, IS_DUT>,
    observer: O,
}

impl<P: SimulatorPolicy, const IS_DUT: bool, O: Observer> ExecuteContext<P>
    for Execution<'_, P, IS_DUT, O>
{
    fn state_mut(&mut self) -> &mut State<P> {
        &mut self.sim.state
    }
    fn observer(&mut self) -> &mut impl Observer {
        &mut self.observer
    }
    fn flush_icache(&mut self) {
        self.sim.icache.flush();
    }
    fn on_ebreak(
        &mut self,
        pc: <P::ISA as remu_isa::isa::IsaDef>::XLEN,
    ) -> Result<<P::ISA as remu_isa::isa::IsaDef>::XLEN, StateError> {
        if !IS_DUT {
            return Err(StateError::BreakpointHit(pc.to_u32()));
        }
        match self.sim.breakpoint_state {
            BreakpointState::Idle => {
                self.sim.breakpoint_state = BreakpointState::Active;
                Err(StateError::BreakpointHit(pc.to_u32()))
            }
            BreakpointState::Active => {
                let orig = self.sim.breakpoints.get(&pc.to_u32()).copied().unwrap();
                self.observer.instruction(pc.to_u32(), orig);
                let decoded = decode::<P>(orig);
                let new_pc = crate::riscv::execute(self, &decoded, pc)?;
                self.sim.breakpoint_state = BreakpointState::Idle;
                Ok(new_pc)
            }
        }
    }
}

impl<P: SimulatorPolicy, const IS_DUT: bool> SimulatorRemu<P, IS_DUT> {
    /// Ask the devices which lines they assert, latch the answer, and take a
    /// pending interrupt, if any, at the current instruction boundary. Returns
    /// whether a trap was entered.
    ///
    /// The fast path samples once per batch (the loop body stays untouched);
    /// the difftest path samples before every instruction, because a reference
    /// model checks every step and would otherwise observe a pending window one
    /// batch earlier or later than the DUT.
    #[inline(always)]
    fn poll_irq(&mut self) -> bool {
        if IS_DUT {
            let device_bits = self.state.bus.irq_pending();
            self.state.irq_sample(device_bits);
        }
        let pc = *self.state.reg.pc;
        match self.state.take_pending_irq(pc) {
            Some(target) => {
                *self.state.reg.pc = target;
                true
            }
            None => false,
        }
    }
}

impl<P: SimulatorPolicy, const IS_DUT: bool, O: Observer> Execution<'_, P, IS_DUT, O> {
    /// Execute one instruction at `pc`, returning the next PC without touching
    /// `state.reg.pc` (the caller decides when to sync). `data_ptr` is the
    /// I-cache backing pointer, taken once by the caller so LLVM can keep it
    /// in a register across the batch loop.
    #[inline(always)]
    fn step_once_at<const TRACE: u64>(
        &mut self,
        pc: <P::ISA as remu_isa::isa::IsaDef>::XLEN,
        data_ptr: *mut crate::icache::CacheEntry,
    ) -> Result<<P::ISA as remu_isa::isa::IsaDef>::XLEN, SimulatorInnerError> {
        use remu_types::TraceFlags;
        // The `decoded` reference passed to execution aliases the cache line
        // directly, avoiding a stack copy of `DecodedInst` on every hit.
        // Safety: the I-cache is never moved or dropped while `self` is alive;
        // `execute` only re-borrows `&mut self` and never writes the
        // cache line (the cache is separate from `state`, so no aliasing).
        let pc_u32 = pc.to_u32();
        let entry_ptr = unsafe { data_ptr.add((pc.to_usize() as usize) & (ICACHE_SIZE - 1)) };
        let entry = unsafe { &mut *entry_ptr };
        if !O::NEEDS_WORD && entry.addr == pc_u32 {
            let decoded: &DecodedInst = unsafe { &(*entry_ptr).decoded };
            let new_pc = crate::riscv::execute(self, decoded, pc).map_err(from_state_error)?;
            if TraceFlags::instruction(TRACE) && IS_DUT {
                let inst = if let Some(&orig) = self.sim.breakpoints.get(&pc_u32) {
                    orig
                } else {
                    self.sim
                        .state
                        .bus
                        .read_32(pc.to_usize())
                        .map_err(|e| from_state_error(StateError::from(e)))
                        .unwrap()
                };
                self.sim.tracer.borrow().disasm(pc.to_u64(), inst);
            }
            return Ok(new_pc);
        }
        let inst = self
            .sim
            .state
            .bus
            .read_32(pc.to_usize())
            .map_err(|e| from_state_error(StateError::from(e)))?;
        if TraceFlags::instruction(TRACE) && IS_DUT {
            let trace_inst = if let Some(&orig) = self.sim.breakpoints.get(&pc_u32) {
                orig
            } else {
                inst
            };
            self.sim.tracer.borrow().disasm(pc.to_u64(), trace_inst);
        }
        self.observer.instruction(pc_u32, inst);
        let d = decode::<P>(inst);
        if !O::NEEDS_WORD {
            entry.addr = pc_u32;
            entry.decoded = d;
        }
        crate::riscv::execute(self, &d, pc).map_err(from_state_error)
    }

    #[inline(always)]
    fn step_with<const TRACE: u64>(&mut self) -> Result<(), SimulatorInnerError> {
        if self.sim.poll_irq() {
            let csr = &self.sim.state.reg.csr;
            self.observer.instruction(csr.mepc, 0);
            self.observer.trap(csr.mcause);
            return Ok(());
        }
        let pc = *self.sim.state.reg.pc;
        let data_ptr = self.sim.icache.as_mut_ptr();
        *self.sim.state.reg.pc = self.step_once_at::<TRACE>(pc, data_ptr)?;
        Ok(())
    }
}

impl<P: SimulatorPolicy, const IS_DUT: bool> SimulatorCore<P> for SimulatorRemu<P, IS_DUT> {
    fn new(
        opt: CpuOption,
        tracer: TracerDyn,
        _interrupt: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<Self, String> {
        Ok(Self {
            state: State::new(opt.state.clone(), tracer.clone(), IS_DUT),
            tracer,
            icache: Icache::new(),
            breakpoints: HashMap::new(),
            breakpoint_state: BreakpointState::default(),
        })
    }

    fn state(&self) -> &State<P> {
        &self.state
    }

    fn state_mut(&mut self) -> &mut State<P> {
        &mut self.state
    }

    #[inline(always)]
    fn sync_irq(&mut self, device_bits: u32) {
        self.state.irq_sample(device_bits);
    }

    #[inline(always)]
    fn take_observer_events(&mut self) -> Vec<remu_state::bus::ObserverEvent> {
        SimulatorCore::state_mut(self).bus.take_observer_events()
    }

    #[inline(always)]
    fn step_once<const TRACE: u64>(&mut self) -> Result<(), SimulatorInnerError> {
        Execution {
            sim: self,
            observer: (),
        }
        .step_with::<TRACE>()
    }

    fn step_observed<const TRACE: u64>(&mut self) -> (bool, Result<(), SimulatorInnerError>) {
        let mut exec = Execution {
            sim: self,
            observer: Count::default(),
        };
        let result = exec.step_with::<TRACE>();
        let retired = !exec.observer.trapped
            && matches!(result, Ok(()) | Err(SimulatorInnerError::ProgramExit(_)));
        (retired, result)
    }

    fn step_recorded<const TRACE: u64>(&mut self) -> (Retirement, Result<(), SimulatorInnerError>) {
        let mut exec = Execution {
            sim: self,
            observer: Retirement::default(),
        };
        let result = exec.step_with::<TRACE>();
        let mut record = exec.observer;
        record.retired = record.trap.is_none()
            && matches!(result, Ok(()) | Err(SimulatorInnerError::ProgramExit(_)));
        (record, result)
    }

    /// Batch loop without ref/difftest: keep the PC in a register across the
    /// whole batch and sync it once at the end, instead of once per step.
    #[inline(always)]
    fn run_batch<const TRACE: u64>(&mut self, max: usize) -> Result<(), SimulatorInnerError> {
        // Safety: the I-cache is never moved or dropped while `self` is alive.
        let data_ptr = unsafe { (*&raw mut self.icache).as_mut_ptr() };
        let mut pc = *self.state.reg.pc;
        let mut exec = Execution {
            sim: self,
            observer: (),
        };
        let mut i = 0usize;
        while i < max {
            pc = exec.step_once_at::<TRACE>(pc, data_ptr)?;
            i += 1;
        }
        *self.state.reg.pc = pc;
        self.poll_irq();
        Ok(())
    }

    #[inline(always)]
    fn sync_regs_from(&mut self, reg: &RiscvReg<P::ISA>) {
        self.state.reg.pc = reg.pc;
        self.state.reg.gpr = reg.gpr;
        self.state.reg.fpr = reg.fpr;
        self.state.reg.vr = reg.vr.clone();
        self.state.reg.csr = reg.csr.clone();
    }

    #[inline(always)]
    fn regs_match(&self, dut_reg: &RiscvReg<P::ISA>) -> bool {
        self.regs_diff(dut_reg).is_empty()
    }

    fn regs_diff(&self, dut_reg: &RiscvReg<P::ISA>) -> Vec<DifftestMismatchItem> {
        use remu_isa::isa::reg::{GprState, PcState, RegDiff};
        let mut out = Vec::new();
        let (r, d) = (&self.state.reg, dut_reg);
        if P::ISA::HAS_F {
            let fs = |v: u32| (v >> 13) & 3;
            if fs(r.csr.mstatus) != fs(d.csr.mstatus) {
                out.push(DifftestMismatchItem {
                    group: DifftestGroup::Reg(DifftestRegGroup::Csr),
                    name: "mstatus.fs".into(),
                    ref_val: fs(r.csr.mstatus).into_all(),
                    dut_val: fs(d.csr.mstatus).into_all(),
                });
            }
        }
        for (name, ref_val, dut_val) in
            PcState::<<P::ISA as remu_isa::isa::IsaDef>::XLEN>::diff(&r.pc, &d.pc)
        {
            out.push(DifftestMismatchItem {
                group: DifftestGroup::Reg(DifftestRegGroup::Pc),
                name,
                ref_val,
                dut_val,
            });
        }
        for (name, ref_val, dut_val) in
            GprState::<<P::ISA as remu_isa::isa::IsaDef>::XLEN>::diff(&r.gpr, &d.gpr)
        {
            out.push(DifftestMismatchItem {
                group: DifftestGroup::Reg(DifftestRegGroup::Gpr),
                name,
                ref_val,
                dut_val,
            });
        }
        for (name, ref_val, dut_val) in
            <P::ISA as remu_isa::isa::IsaDef>::FprState::diff(&r.fpr, &d.fpr)
        {
            out.push(DifftestMismatchItem {
                group: DifftestGroup::Reg(DifftestRegGroup::Fpr),
                name,
                ref_val,
                dut_val,
            });
        }
        for (name, ref_val, dut_val) in
            <<P::ISA as remu_isa::isa::IsaDef>::VConfig as remu_isa::isa::v::VConfig>::VrState::diff(
                &r.vr, &d.vr,
            )
        {
            out.push(DifftestMismatchItem {
                group: DifftestGroup::Reg(DifftestRegGroup::Vr),
                name,
                ref_val,
                dut_val,
            });
        }
        out
    }

    fn state_exec(&mut self, subcmd: &StateCmd) -> Result<(), SimulatorInnerError> {
        self.state.execute(subcmd).map_err(from_state_error)?;
        Ok(())
    }

    fn mem_compare(&mut self, addr: usize, dut_data: &[u8]) -> Option<Box<[u8]>> {
        if IS_DUT {
            return None;
        }
        let mut buf = vec![0u8; dut_data.len()];
        SimulatorCore::state_mut(self)
            .bus
            .read_bytes(addr, &mut buf)
            .ok()?;
        if buf == dut_data {
            None
        } else {
            Some(buf.into_boxed_slice())
        }
    }
}

impl<P: SimulatorPolicy> SimulatorDut for SimulatorRemu<P, true> {
    type Policy = P;

    fn set_breakpoint(&mut self, addr: u32) -> Result<(), SimulatorInnerError> {
        if addr % 4 != 0 {
            return Err(SimulatorInnerError::BreakpointError(
                BreakpointErrorKind::NotAligned,
            ));
        }
        if self.breakpoints.contains_key(&addr) {
            return Ok(());
        }
        let orig = self
            .state
            .bus
            .read_32(addr as usize)
            .map_err(StateError::from)
            .map_err(SimulatorInnerError::from)?;
        self.state
            .bus
            .write_32_no_observer(addr as usize, EBREAK_INST)
            .map_err(StateError::from)
            .map_err(SimulatorInnerError::from)?;
        self.breakpoints.insert(addr, orig);
        self.icache.invalidate(addr);
        Ok(())
    }

    fn del_breakpoint(&mut self, addr: u32) -> Result<(), SimulatorInnerError> {
        if let Some(orig) = self.breakpoints.remove(&addr) {
            self.state
                .bus
                .write_32_no_observer(addr as usize, orig)
                .map_err(StateError::from)
                .map_err(SimulatorInnerError::from)?;
            self.icache.invalidate(addr);
            Ok(())
        } else {
            Err(SimulatorInnerError::BreakpointError(
                BreakpointErrorKind::NotFound(addr),
            ))
        }
    }

    fn print_breakpoints(&self) {
        let mut addrs: Vec<u32> = self.breakpoints.keys().copied().collect();
        addrs.sort();
        self.tracer.borrow().breakpoint_print(&addrs);
    }
}

impl<P: SimulatorPolicy> SimulatorRef<P> for SimulatorRemu<P, false> {
    const ENABLE: bool = true;
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use remu_isa::WordOps;
    use remu_isa::Xlen;
    use remu_isa::isa::IsaDef;
    use remu_isa::isa::RV32IM_zve32x_zvl128b;
    use remu_isa::isa::reg::{RegAccess, VectorCsrState, VrState};

    use crate::ExecuteContext;
    use crate::riscv::decode;

    type P = remu_state::StateFastProfile<RV32IM_zve32x_zvl128b>;

    struct TestCtx {
        observer: (),
        state: remu_state::State<P>,
    }

    impl ExecuteContext<P> for TestCtx {
        fn observer(&mut self) -> &mut impl super::Observer {
            &mut self.observer
        }
        fn state_mut(&mut self) -> &mut remu_state::State<P> {
            &mut self.state
        }
    }

    struct NoTracer;

    impl remu_types::Tracer for NoTracer {
        fn print(&self, _message: &str) {}
        fn mem_print(
            &self,
            _begin: usize,
            _data: &[u8],
            _result: Result<(), Box<dyn remu_types::DynDiagError>>,
        ) {
        }
        fn mem_show(
            &self,
            _begin: usize,
            _data: Result<remu_isa::AllUsize, Box<dyn remu_types::DynDiagError>>,
        ) {
        }
        fn mem_show_map(&self, _map: Vec<(String, std::ops::Range<usize>)>) {}
        fn reg_print(
            &self,
            _regs: &[(remu_isa::isa::reg::Gpr, remu_isa::AllUsize); 32],
            _range: std::ops::Range<usize>,
        ) {
        }
        fn reg_show(&self, _index: remu_isa::isa::reg::Gpr, _data: remu_isa::AllUsize) {}
        fn disasm(&self, _pc: u64, _inst: u32) {}
    }

    fn x(v: u64) -> <<P as remu_state::StatePolicy>::ISA as IsaDef>::XLEN {
        <<P as remu_state::StatePolicy>::ISA as IsaDef>::XLEN::from_u64(v)
    }

    fn ctx() -> TestCtx {
        let tracer: remu_types::TracerDyn = Rc::new(RefCell::new(NoTracer));
        TestCtx {
            observer: (),
            state: remu_state::State::new(
                remu_state::StateOption {
                    bus: remu_state::bus::BusOption {
                        mem_base: None,
                        mem_addon: Vec::new(),
                        dev_base: None,
                        dev_addon: Vec::new(),
                        mem: Vec::new(),
                        devices: Vec::new(),
                        elf: None,
                        system_resources: Default::default(),
                        firmware: None,
                        app: None,
                        app_args: None,
                    },
                    reg: remu_state::reg::RegOption {
                        init_pc: 0x8000_0000,
                    },
                },
                tracer,
                false,
            ),
        }
    }

    #[test]
    fn clint_timer_interrupt_reaches_the_core() {
        use remu_isa::isa::reg::irq;
        use remu_state::bus::BusOption;

        let tracer: remu_types::TracerDyn = Rc::new(RefCell::new(NoTracer));
        let mut state = remu_state::State::<P>::new(
            remu_state::StateOption {
                bus: BusOption {
                    mem_base: None,
                    mem_addon: Vec::new(),
                    dev_base: None,
                    dev_addon: Vec::new(),
                    mem: Vec::new(),
                    // No explicit device list: the built-in set (uart16550,
                    // sifive_test_finisher, clint) applies.
                    devices: Vec::new(),
                    elf: None,
                    system_resources: Default::default(),
                    firmware: None,
                    app: None,
                    app_args: None,
                },
                reg: remu_state::reg::RegOption {
                    init_pc: 0x8000_0000,
                },
            },
            tracer,
            true,
        );

        state.reg.csr.mtvec = 0x8000_1000;
        state.reg.csr.mie = irq::MTIP;
        state.reg.csr.set_mstatus_mie(true);

        // A deadline in the past: the comparator line is asserted right away.
        state.bus.write_64(0x0200_4000, 0).unwrap();
        let lines = state.bus.irq_pending();
        assert_eq!(lines & irq::MTIP, irq::MTIP, "CLINT raises MTIP");

        state.irq_sample(lines);
        let target = state
            .take_pending_irq(x(0x8000_0200))
            .expect("timer interrupt taken");

        assert_eq!(target, x(0x8000_1000));
        assert_eq!(state.reg.csr.mcause, 0x8000_0007);
        assert_eq!(state.reg.csr.mepc, 0x8000_0200);
    }

    fn test_sim<Q: remu_simulator::SimulatorPolicy>() -> super::SimulatorRemu<Q, true> {
        use std::sync::Arc;
        use std::sync::atomic::AtomicBool;

        use remu_simulator::SimulatorCore;

        let tracer: remu_types::TracerDyn = Rc::new(RefCell::new(NoTracer));
        let opt = remu_simulator::CpuOption {
            state: remu_state::StateOption {
                bus: remu_state::bus::BusOption {
                    mem_base: None,
                    mem_addon: Vec::new(),
                    dev_base: None,
                    dev_addon: Vec::new(),
                    mem: Vec::new(),
                    devices: Vec::new(),
                    elf: None,
                    system_resources: Default::default(),
                    firmware: None,
                    app: None,
                    app_args: None,
                },
                reg: remu_state::reg::RegOption {
                    init_pc: 0x8000_0000,
                },
            },
            ..Default::default()
        };
        super::SimulatorRemu::<Q, true>::new(opt, tracer, Arc::new(AtomicBool::new(false))).unwrap()
    }

    #[test]
    fn recorded_step_follows_actual_writes_and_breakpoint_resume() {
        use remu_isa::isa::RV32IMF;
        use remu_simulator::{FpTrace, SimulatorCore, SimulatorDut, SimulatorInnerError};

        let mut sim = test_sim::<remu_state::StateFastProfile<RV32IMF>>();
        let pc = 0x8000_0000;
        sim.state.reg.csr.set_mstatus_fs_dirty();
        for (index, word) in [0x02a00293, 0xf0028053, 0xe0000353, 0x13, 0x73]
            .into_iter()
            .enumerate()
        {
            sim.state
                .bus
                .write_32(pc as usize + 4 * index, word)
                .unwrap();
        }
        sim.run_batch::<0>(1).unwrap();
        sim.set_breakpoint(pc + 4).unwrap();
        let (stop, result) = sim.step_recorded::<0>();
        assert!(matches!(result, Err(SimulatorInnerError::BreakpointHit(_))));
        assert!(!stop.retired);
        let (write, result) = sim.step_recorded::<0>();
        result.unwrap();
        assert!(write.retired);
        assert_eq!((write.pc, write.inst), (pc + 4, 0xf0028053));
        assert_eq!(
            write.fp,
            Some(FpTrace {
                write: Some((0, 42)),
                dirty: true
            })
        );
        assert_eq!(write.gpr, None);
        let (read, result) = sim.step_recorded::<0>();
        result.unwrap();
        assert_eq!(read.gpr, Some((6, 42)));
        assert_eq!(read.fp.unwrap().write, None);
        let (nop, result) = sim.step_recorded::<0>();
        result.unwrap();
        assert!(nop.retired);
        assert_eq!((nop.gpr, nop.fp), (None, None));
        let (trap, result) = sim.step_recorded::<0>();
        result.unwrap();
        assert!(!trap.retired);
        assert_eq!(trap.trap, Some(11));
        assert_eq!(trap.inst, 0x73);
    }

    #[test]
    fn count_only_excludes_synchronous_traps_without_f() {
        use remu_simulator::SimulatorCore;
        let mut sim = test_sim::<P>();
        sim.state.bus.write_32(0x8000_0000, 0x13).unwrap();
        sim.state.bus.write_32(0x8000_0004, 0x73).unwrap();
        for expected in [true, false] {
            let (retired, result) = sim.step_observed::<0>();
            result.unwrap();
            assert_eq!(retired, expected);
        }
    }

    fn sim_with_pending_irq() -> super::SimulatorRemu<P, true> {
        use remu_isa::isa::reg::irq;
        use remu_simulator::SimulatorCore;
        let mut sim = test_sim::<P>();

        {
            let state = SimulatorCore::state_mut(&mut sim);
            // 0x8000_0000: `jal x0, 0` (spin), 0x8000_0100: `nop` (handler).
            state.bus.write_32(0x8000_0000, 0x0000_006F).unwrap();
            state.bus.write_32(0x8000_0100, 0x0000_0013).unwrap();
            state.reg.csr.mtvec = 0x8000_0100;
            state.reg.csr.mie = irq::MTIP;
            state.reg.csr.set_mstatus_mie(true);
            // A deadline in the past: MTIP is asserted at the first sample.
            state.bus.write_64(0x0200_4000, 0).unwrap();
        }
        sim
    }

    #[test]
    fn polling_takes_the_trap_at_the_boundary() {
        use remu_simulator::SimulatorCore;

        let mut sim = sim_with_pending_irq();

        // Fast path: the batch retires `max` instructions, then the trap is
        // taken at the boundary, so mepc is the first instruction not executed.
        sim.run_batch::<0>(4).unwrap();
        assert_eq!(*sim.state().reg.pc, x(0x8000_0100));
        assert_eq!(sim.state().reg.csr.mcause, 0x8000_0007);
        assert_eq!(sim.state().reg.csr.mepc, 0x8000_0000);

        // MIE was cleared on entry, so the still-asserted line does not fire
        // again; the handler's first instruction executes normally.
        sim.step_once::<0>().unwrap();
        assert_eq!(*sim.state().reg.pc, x(0x8000_0104));
        assert_eq!(sim.state().reg.csr.mepc, 0x8000_0000);
    }

    #[test]
    fn step_once_enters_trap_without_retiring() {
        use remu_simulator::SimulatorCore;

        let mut sim = sim_with_pending_irq();

        // A reference model's `step` returns as soon as it takes the trap; the
        // DUT must not execute the handler's first instruction in that step.
        sim.step_once::<0>().unwrap();
        assert_eq!(*sim.state().reg.pc, x(0x8000_0100));
        assert_eq!(sim.state().reg.csr.mcause, 0x8000_0007);
        assert_eq!(sim.state().reg.csr.mepc, 0x8000_0000);

        // MIE was cleared on entry, so the next step runs the handler.
        sim.step_once::<0>().unwrap();
        assert_eq!(*sim.state().reg.pc, x(0x8000_0104));
    }

    /// Adapters must derive the next PC from the `pc` argument.
    ///
    /// `state.reg.pc` is only synced at batch boundaries (`run_batch` keeps the
    /// PC in a local), so deriving the next PC from it makes the batch re-execute
    /// the instructions between the last sync point and the vector instruction,
    /// repeating their side effects.
    #[test]
    fn vector_adapters_return_next_pc_from_argument() {
        let mut c = ctx();
        c.state.reg.csr.set_mstatus_vs_dirty();

        // A stale sync value that must not leak into the returned PC.
        *c.state.reg.pc = x(0x8000_0000);

        // vsetivli zero, 2, e32, m1, ta, ma (OP_V adapter).
        let pc = x(0x8000_1000);
        let setivli = decode::<P>(0xcd017057);
        let next = crate::riscv::execute(&mut c, &setivli, pc).unwrap();
        assert_eq!(next.to_u64(), 0x8000_1004);

        // vse8.v v8, (a0) (STORE_FP adapter), hitting the default RAM region.
        let v8 = [0xAAu8, 0xBB, 0xCC, 0xDD, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        c.state.reg.vr.raw_write(8, &v8);
        c.state.reg.csr.vector.set_vtype(0);
        c.state.reg.csr.vector.set_vl(4);
        c.state.reg.gpr.raw_write(10, x(0x8000_0000));
        let pc = x(0x8000_2000);
        let vse8 = decode::<P>(0x02050427);
        let next = crate::riscv::execute(&mut c, &vse8, pc).unwrap();
        assert_eq!(next.to_u64(), 0x8000_2004);
        for (i, want) in [0xAAu8, 0xBB, 0xCC, 0xDD].iter().enumerate() {
            assert_eq!(c.state.bus.read_8(0x8000_0000 + i).unwrap(), *want);
        }
    }
}
