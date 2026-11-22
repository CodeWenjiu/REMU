use std::ffi::CString;
use std::marker::PhantomData;
use std::os::raw::c_uint;

use dlopen2::wrapper::Container;

use remu_isa::isa::IsaDef;
use remu_isa::isa::reg::IntoAllUsize;
use remu_isa::isa::reg::{CSRS_FOR_DIFFTEST_BASE, Fpr, Gpr, RegAccess, VrState};
use remu_isa::{AllUsize, WordOps, Xlen};
use remu_state::bus::{BusOption, MemoryEntry, try_load_elf_images, write_app_args_to_entries};
use remu_state::reg::riscv::RiscvReg;
use remu_state::{State, StateCmd};
use remu_types::{DifftestGroup, DifftestMismatchItem, DifftestRegGroup, TracerDyn};

use remu_simulator::{
    RefErrorKind, SimulatorCore, SimulatorInnerError, SimulatorOption, SimulatorPolicy,
    SimulatorRef,
};

use crate::ffi::{DifftestMemLayout, DifftestRegs, SpikeApi, SpikeDifftestCtx};
use crate::runtime::ensure_spike_loaded;

#[inline]
fn get_spike_fns() -> &'static Container<SpikeApi> {
    ensure_spike_loaded().expect("spike .so not loaded")
}

pub struct SimulatorSpike<P: SimulatorPolicy> {
    ctx: Option<SpikeDifftestCtx>,
    tracer: TracerDyn,
    bus_option: BusOption,
    /// Last interrupt bitmap pushed into Spike. Identical values are dropped
    /// here so the caller does not have to track them.
    last_irq: u32,
    _marker: PhantomData<P>,
}

impl<P: SimulatorPolicy> SimulatorCore<P> for SimulatorSpike<P> {
    fn new(
        opt: SimulatorOption,
        tracer: TracerDyn,
        _interrupt: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> Self {
        let bus_option = opt.state.bus.clone();

        let mut memory: Vec<MemoryEntry> = bus_option
            .resolve_mem_regions()
            .iter()
            .map(|region| {
                MemoryEntry::new(region.clone())
                    .expect("invalid memory region spec (should be validated before)")
            })
            .collect();

        try_load_elf_images(&mut memory, &bus_option.images(), &tracer);
        write_app_args_to_entries(&mut memory, &bus_option.app_args);

        if memory.is_empty() {
            return Self {
                ctx: None,
                tracer,
                bus_option,
                last_irq: 0,
                _marker: PhantomData,
            };
        }

        let spike_fns = match ensure_spike_loaded() {
            Ok(fns) => fns,
            Err(e) => {
                tracer
                    .borrow()
                    .print(&format!("spike .so load failed: {e}"));
                return Self {
                    ctx: None,
                    tracer,
                    bus_option,
                    last_irq: 0,
                    _marker: PhantomData,
                };
            }
        };

        let layout: Vec<DifftestMemLayout> = memory
            .iter()
            .map(|m| DifftestMemLayout {
                guest_base: m.range.start,
                size: m.range.end - m.range.start,
            })
            .collect();

        let init_pc = opt.state.reg.init_pc;
        let init_gpr = [0u64; 32];

        let isa_str = CString::new(P::ISA::SPIKE_ISA_STR).expect("ISA string contains null");
        let xlen: c_uint = <<P::ISA as IsaDef>::XLEN as Xlen>::BITS;

        let ctx = unsafe {
            spike_fns.init(
                layout.as_ptr(),
                layout.len(),
                init_pc as u64,
                init_gpr.as_ptr(),
                xlen,
                isa_str.as_ptr(),
            )
        };

        let ctx = if ctx.is_null() {
            None
        } else {
            let ctx = Some(ctx);
            for m in &memory {
                let (base, ptr, size) = m.difftest_raw_region_read();
                unsafe {
                    spike_fns.copy_mem(ctx.unwrap(), base, ptr, size);
                }
            }
            let expected_vlenb = P::ISA::VLENB as usize;
            let spike_vlenb = unsafe { spike_fns.get_vlenb(ctx.unwrap()) };
            assert!(
                spike_vlenb == expected_vlenb,
                "Spike VLENB mismatch: Spike has {}, we expect {} (ISA: {})",
                spike_vlenb,
                expected_vlenb,
                P::ISA::SPIKE_ISA_STR
            );
            ctx
        };

        Self {
            ctx,
            tracer,
            bus_option,
            last_irq: 0,
            _marker: PhantomData,
        }
    }

    fn state(&self) -> &State<P> {
        unreachable!("state() must not be called on Spike ref simulator")
    }

    fn state_mut(&mut self) -> &mut State<P> {
        unreachable!("state_mut() must not be called on Spike ref simulator")
    }

    fn step_once<const TRACE: u64>(&mut self) -> Result<(), SimulatorInnerError> {
        let _ = TRACE;
        let Some(ctx) = self.ctx else {
            return Err(SimulatorInnerError::RefError(RefErrorKind::NotInitialized));
        };

        let fns = get_spike_fns();
        let ret = unsafe { fns.step(ctx) };

        match ret {
            0 => Ok(()),
            1 => Err(SimulatorInnerError::RefError(RefErrorKind::NotInitialized)),
            _ => Err(SimulatorInnerError::RefError(RefErrorKind::StepFailed(ret))),
        }
    }

    fn sync_regs_from(&mut self, reg: &RiscvReg<P::ISA>) {
        let fns = get_spike_fns();
        let regs = reg_to_difftest_regs::<P>(reg);
        if let Some(ctx) = self.ctx {
            unsafe { fns.sync_regs_to_spike(ctx, &regs) };
        }

        let vlenb = P::ISA::VLENB as usize;
        if vlenb > 0 {
            if let Some(ctx) = self.ctx {
                let bytes = reg.vr.raw_bytes();
                unsafe { fns.sync_vr_to_spike(ctx, bytes.as_ptr(), bytes.len()) };
            }
        }
    }

    fn sync_irq(&mut self, device_bits: u32) {
        let Some(ctx) = self.ctx else {
            return;
        };
        if device_bits == self.last_irq {
            return;
        }
        self.last_irq = device_bits;
        unsafe { get_spike_fns().set_mip(ctx, device_bits) };
    }

    fn regs_diff(&self, dut_reg: &RiscvReg<P::ISA>) -> Vec<DifftestMismatchItem> {
        let Some(ctx) = self.ctx else {
            return vec![];
        };

        let fns = get_spike_fns();
        let pc_ptr = unsafe { fns.get_pc_ptr(ctx) };
        let gpr_ptr = unsafe { fns.get_gpr_ptr(ctx) };
        if pc_ptr.is_null() || gpr_ptr.is_null() {
            return vec![];
        }

        let mut out = Vec::new();
        // RV32: spike sign-extends reg_t values; compare only the XLEN-wide bits.
        let xlen_mask: u64 = if <<P::ISA as IsaDef>::XLEN as Xlen>::BITS == 64 {
            u64::MAX
        } else {
            0xffff_ffff
        };
        let ref_pc = unsafe { *pc_ptr };

        if (ref_pc & xlen_mask) != ((*dut_reg.pc).to_u64() & xlen_mask) {
            out.push(DifftestMismatchItem {
                group: DifftestGroup::Reg(DifftestRegGroup::Pc),
                name: "pc".to_string(),
                ref_val: AllUsize::U64(ref_pc & xlen_mask),
                dut_val: remu_isa::AllUsize::U64((*dut_reg.pc).to_u64() & xlen_mask),
            });
        }

        for i in 0..32 {
            let r = unsafe { *gpr_ptr.add(i) };
            let d = dut_reg.gpr.raw_read(i);
            if (r & xlen_mask) != (d.to_u64() & xlen_mask) {
                let name = Gpr::from_repr(i)
                    .map(|g| g.to_string())
                    .unwrap_or_else(|| format!("x{i}"));
                out.push(DifftestMismatchItem {
                    group: DifftestGroup::Reg(DifftestRegGroup::Gpr),
                    name,
                    ref_val: AllUsize::U64(r & xlen_mask),
                    dut_val: remu_isa::AllUsize::U64(d.to_u64() & xlen_mask),
                });
            }
        }

        if P::ISA::HAS_F {
            for i in 0..32 {
                let r = unsafe { fns.get_fpr(ctx, i) };
                let d = dut_reg.fpr.raw_read(i);
                if r != d {
                    let name = Fpr::from_repr(i)
                        .map(|f| f.to_string())
                        .unwrap_or_else(|| format!("f{i}"));
                    out.push(DifftestMismatchItem {
                        group: DifftestGroup::Reg(DifftestRegGroup::Fpr),
                        name,
                        ref_val: AllUsize::U32(r),
                        dut_val: AllUsize::U32(d),
                    });
                }
            }
        }

        for csr in CSRS_FOR_DIFFTEST_BASE {
            let mask = csr.diff_mask();
            if mask == 0 {
                continue;
            }
            let ref_val = unsafe { fns.get_csr(ctx, csr.addr()) };
            let dut_val = dut_reg.read_csr(*csr);
            if (ref_val & mask) != (dut_val & mask) {
                out.push(DifftestMismatchItem {
                    group: DifftestGroup::Reg(DifftestRegGroup::Csr),
                    name: csr.to_string(),
                    ref_val: AllUsize::U32(ref_val),
                    dut_val: AllUsize::U32(dut_val),
                });
            }
        }

        let vlenb = P::ISA::VLENB as usize;
        if vlenb > 0 {
            let vr_ptr = unsafe { fns.get_vr_ptr(ctx) };
            if !vr_ptr.is_null() {
                for i in 0..32 {
                    let ref_slice =
                        unsafe { std::slice::from_raw_parts(vr_ptr.add(i * vlenb), vlenb) };
                    let dut_slice = dut_reg.vr.raw_read(i);
                    if ref_slice != dut_slice {
                        let (ref_val, dut_val) = if vlenb <= 16 {
                            let mut rb = [0u8; 16];
                            let mut db = [0u8; 16];
                            rb[..vlenb].copy_from_slice(ref_slice);
                            db[..vlenb].copy_from_slice(dut_slice);
                            (
                                AllUsize::U128(u128::from_le_bytes(rb)),
                                AllUsize::U128(u128::from_le_bytes(db)),
                            )
                        } else {
                            (AllUsize::U64(0), AllUsize::U64(0))
                        };
                        out.push(DifftestMismatchItem {
                            group: DifftestGroup::Reg(DifftestRegGroup::Vr),
                            name: format!("v{i}"),
                            ref_val,
                            dut_val,
                        });
                    }
                }
            }
        }

        out
    }

    fn mem_compare(&mut self, addr: usize, dut_data: &[u8]) -> Option<Box<[u8]>> {
        let ctx = self.ctx?;
        let mut buf = vec![0u8; dut_data.len()];
        if unsafe { get_spike_fns().read_mem(ctx, addr, buf.as_mut_ptr(), buf.len()) } != 0 {
            return None;
        }
        if buf == dut_data {
            None
        } else {
            Some(buf.into_boxed_slice())
        }
    }

    fn state_exec(&mut self, subcmd: &StateCmd) -> Result<(), SimulatorInnerError> {
        let Some(ctx) = self.ctx else {
            return Err(SimulatorInnerError::RefError(RefErrorKind::NotInitialized));
        };

        match subcmd {
            StateCmd::Reg { subcmd } => {
                state_exec_reg(ctx, &self.tracer, subcmd)?;
            }
            StateCmd::Bus { subcmd } => {
                state_exec_bus(ctx, &self.tracer, &self.bus_option, subcmd)?;
            }
        }
        Ok(())
    }
}

impl<P: SimulatorPolicy> SimulatorRef<P> for SimulatorSpike<P> {
    const ENABLE: bool = true;
}

impl<P: SimulatorPolicy> Drop for SimulatorSpike<P> {
    fn drop(&mut self) {
        if let Some(ctx) = self.ctx.take() {
            unsafe { get_spike_fns().fini(ctx) };
        }
    }
}

fn reg_to_difftest_regs<P: SimulatorPolicy>(reg: &RiscvReg<P::ISA>) -> DifftestRegs {
    let mut gpr = [0u64; 32];
    for i in 0..32 {
        gpr[i] = reg.gpr.raw_read(i).to_u64();
    }
    DifftestRegs {
        pc: (*reg.pc).to_u64(),
        gpr,
    }
}

fn state_exec_reg(
    ctx: SpikeDifftestCtx,
    tracer: &TracerDyn,
    cmd: &remu_state::reg::RegCmd,
) -> Result<(), SimulatorInnerError> {
    use remu_state::reg::{CsrRegCmd, FprRegCmd, PcRegCmd, VrRegCmd};

    let pc_ptr = unsafe { get_spike_fns().get_pc_ptr(ctx) };
    let gpr_ptr = unsafe { get_spike_fns().get_gpr_ptr(ctx) };
    if pc_ptr.is_null() || gpr_ptr.is_null() {
        return Err(SimulatorInnerError::RefError(RefErrorKind::NullPtr));
    }
    let pc = unsafe { *pc_ptr };

    match cmd {
        remu_state::reg::RegCmd::Pc { subcmd } => match subcmd {
            PcRegCmd::Read => {
                tracer.borrow().reg_show_pc(pc.into_all());
            }
            PcRegCmd::Write { value } => {
                let mut new_gpr = [0u64; 32];
                for i in 0..32 {
                    new_gpr[i] = unsafe { *gpr_ptr.add(i) };
                }
                let new_regs = DifftestRegs {
                    pc: *value as u64,
                    gpr: new_gpr,
                };
                unsafe { get_spike_fns().sync_regs_to_spike(ctx, &new_regs) };
            }
        },
        remu_state::reg::RegCmd::Gpr { subcmd } => match subcmd {
            remu_state::reg::GprRegCmd::Read { index } => {
                let idx = index.idx();
                let val = unsafe { *gpr_ptr.add(idx) };
                tracer.borrow().reg_show(*index, val.into_all());
            }
            remu_state::reg::GprRegCmd::Print { range } => {
                let regs_arr: [(Gpr, AllUsize); 32] = core::array::from_fn(|i| {
                    (
                        Gpr::from_repr(i).expect("valid"),
                        unsafe { *gpr_ptr.add(i) }.into_all(),
                    )
                });
                tracer.borrow().reg_print(&regs_arr, range.clone());
            }
            remu_state::reg::GprRegCmd::Write { index, value } => {
                let mut new_gpr = [0u64; 32];
                for i in 0..32 {
                    new_gpr[i] = unsafe { *gpr_ptr.add(i) };
                }
                if index.idx() != 0 {
                    new_gpr[index.idx()] = *value as u64;
                }
                let new_regs = DifftestRegs { pc, gpr: new_gpr };
                unsafe { get_spike_fns().sync_regs_to_spike(ctx, &new_regs) };
            }
        },
        remu_state::reg::RegCmd::Fpr { subcmd } => match subcmd {
            FprRegCmd::Read { index } => {
                tracer.borrow().reg_show_fpr(index.idx(), 0); /* Spike difftest has no FPR */
            }
            FprRegCmd::Print { range } => {
                let regs_vec: Vec<(usize, u32)> =
                    (range.start..range.end).map(|i| (i, 0)).collect();
                tracer.borrow().reg_print_fpr(&regs_vec, range.clone());
            }
            FprRegCmd::Write { .. } => { /* Spike difftest has no FPR write; ignore */ }
        },
        remu_state::reg::RegCmd::Vr { subcmd } => {
            let vlenb = unsafe { get_spike_fns().get_vlenb(ctx) };
            let vr_ptr = unsafe { get_spike_fns().get_vr_ptr(ctx) };
            let has_vr = !vr_ptr.is_null() && vlenb > 0;

            match subcmd {
                VrRegCmd::Read { index } => {
                    if has_vr && (*index) < 32 {
                        let slice = unsafe {
                            std::slice::from_raw_parts(vr_ptr.add((*index) * vlenb), vlenb)
                        };
                        tracer.borrow().reg_show_vr(*index, slice);
                    } else {
                        tracer.borrow().reg_show_vr(*index, &[]);
                    }
                }
                VrRegCmd::Print { range } => {
                    if has_vr {
                        let regs: Vec<(usize, Vec<u8>)> = (range.start..range.end)
                            .map(|i| {
                                let slice = unsafe {
                                    std::slice::from_raw_parts(vr_ptr.add(i * vlenb), vlenb)
                                };
                                (i, slice.to_vec())
                            })
                            .collect();
                        tracer.borrow().reg_print_vr(&regs, range.clone());
                    } else {
                        let regs: Vec<(usize, Vec<u8>)> =
                            (range.start..range.end).map(|i| (i, vec![])).collect();
                        tracer.borrow().reg_print_vr(&regs, range.clone());
                    }
                }
                VrRegCmd::Write { index, value } => {
                    if has_vr && (*index) < 32 {
                        let merged: Vec<u8> =
                            value.iter().flat_map(|v| v.iter().copied()).collect();
                        let mut buf = vec![0u8; vlenb];
                        let n = merged.len().min(vlenb);
                        buf[..n].copy_from_slice(&merged[..n]);
                        unsafe {
                            get_spike_fns().write_vr_reg(ctx, *index, buf.as_ptr(), buf.len());
                        }
                    }
                }
            }
        }
        remu_state::reg::RegCmd::Csr { subcmd } => match subcmd {
            CsrRegCmd::Read { index } => {
                tracer.borrow().print(&format!("{} = {:#010x}", index, 0)); /* Spike difftest has no CSR */
            }
            CsrRegCmd::Write { .. } => { /* Spike difftest has no CSR write; ignore */ }
        },
    }
    Ok(())
}

fn state_exec_bus(
    ctx: SpikeDifftestCtx,
    tracer: &TracerDyn,
    bus_opt: &BusOption,
    subcmd: &remu_state::bus::BusCmd,
) -> Result<(), SimulatorInnerError> {
    use remu_state::bus::{ReadCommand, WriteCommand};
    use remu_types::DynDiagError;

    match subcmd {
        remu_state::bus::BusCmd::Read { subcmd } => {
            let (addr, width) = match subcmd {
                ReadCommand::U8(a) => (a.addr, 1),
                ReadCommand::U16(a) => (a.addr, 2),
                ReadCommand::U32(a) => (a.addr, 4),
                ReadCommand::U64(a) => (a.addr, 8),
                ReadCommand::U128(a) => (a.addr, 16),
            };
            let mut buf = [0u8; 16];
            let buf_slice = &mut buf[..width];
            let result =
                if unsafe { get_spike_fns().read_mem(ctx, addr, buf_slice.as_mut_ptr(), width) }
                    == 0
                {
                    let v = match width {
                        1 => AllUsize::U8(buf[0]),
                        2 => AllUsize::U16(u16::from_le_bytes([buf[0], buf[1]])),
                        4 => AllUsize::U32(u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]])),
                        8 => AllUsize::U64(u64::from_le_bytes([
                            buf[0], buf[1], buf[2], buf[3], buf[4], buf[5], buf[6], buf[7],
                        ])),
                        16 => AllUsize::U128(u128::from_le_bytes([
                            buf[0], buf[1], buf[2], buf[3], buf[4], buf[5], buf[6], buf[7], buf[8],
                            buf[9], buf[10], buf[11], buf[12], buf[13], buf[14], buf[15],
                        ])),
                        _ => unreachable!(),
                    };
                    Ok(v)
                } else {
                    Err(Box::new(remu_state::bus::BusError::unmapped(addr))
                        as Box<dyn DynDiagError>)
                };
            tracer.borrow().mem_show(addr, result);
        }
        remu_state::bus::BusCmd::Print { addr, count } => {
            const PRINT_BUF_SIZE: usize = 256;
            let count = (*count).min(PRINT_BUF_SIZE);
            let mut buf = [0u8; PRINT_BUF_SIZE];
            let buf_slice = &mut buf[..count];
            let result =
                if unsafe { get_spike_fns().read_mem(ctx, *addr, buf_slice.as_mut_ptr(), count) }
                    == 0
                {
                    Ok(())
                } else {
                    Err(Box::new(remu_state::bus::BusError::unmapped(*addr))
                        as Box<dyn DynDiagError>)
                };
            tracer.borrow().mem_print(*addr, buf_slice, result);
        }
        remu_state::bus::BusCmd::Write { subcmd } => match subcmd {
            WriteCommand::U8 { addr, value } => {
                let bytes = value.to_le_bytes();
                if unsafe { get_spike_fns().write_mem(ctx, *addr, bytes.as_ptr(), bytes.len()) }
                    != 0
                {
                    return Err(SimulatorInnerError::RefError(
                        RefErrorKind::WriteMemFailed { addr: *addr as u64 },
                    ));
                }
            }
            WriteCommand::U16 { addr, value } => {
                let bytes = value.to_le_bytes();
                if unsafe { get_spike_fns().write_mem(ctx, *addr, bytes.as_ptr(), bytes.len()) }
                    != 0
                {
                    return Err(SimulatorInnerError::RefError(
                        RefErrorKind::WriteMemFailed { addr: *addr as u64 },
                    ));
                }
            }
            WriteCommand::U32 { addr, value } => {
                let bytes = value.to_le_bytes();
                if unsafe { get_spike_fns().write_mem(ctx, *addr, bytes.as_ptr(), bytes.len()) }
                    != 0
                {
                    return Err(SimulatorInnerError::RefError(
                        RefErrorKind::WriteMemFailed { addr: *addr as u64 },
                    ));
                }
            }
            WriteCommand::U64 { addr, value } => {
                let bytes = value.to_le_bytes();
                if unsafe { get_spike_fns().write_mem(ctx, *addr, bytes.as_ptr(), bytes.len()) }
                    != 0
                {
                    return Err(SimulatorInnerError::RefError(
                        RefErrorKind::WriteMemFailed { addr: *addr as u64 },
                    ));
                }
            }
            WriteCommand::U128 { addr, value } => {
                let bytes = value.to_le_bytes();
                if unsafe { get_spike_fns().write_mem(ctx, *addr, bytes.as_ptr(), bytes.len()) }
                    != 0
                {
                    return Err(SimulatorInnerError::RefError(
                        RefErrorKind::WriteMemFailed { addr: *addr as u64 },
                    ));
                }
            }
        },
        remu_state::bus::BusCmd::Set { address, value } => {
            let mut addr = *address;
            for chunk in value.iter() {
                if chunk.is_empty() {
                    continue;
                }
                if unsafe { get_spike_fns().write_mem(ctx, addr, chunk.as_ptr(), chunk.len()) } != 0
                {
                    return Err(SimulatorInnerError::RefError(
                        RefErrorKind::WriteMemFailed { addr: addr as u64 },
                    ));
                }
                addr = addr.saturating_add(chunk.len());
            }
        }
        remu_state::bus::BusCmd::MemMap => {
            let map: Vec<(String, std::ops::Range<usize>)> = bus_opt
                .mem
                .iter()
                .map(|m| (m.name.clone(), m.region.clone()))
                .collect();
            tracer.borrow().mem_show_map(map);
        }
    }
    Ok(())
}
