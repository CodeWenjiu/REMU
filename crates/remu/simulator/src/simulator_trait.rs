use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use remu_state::bus::ObserverEvent;
use remu_state::reg::riscv::RiscvReg;
use remu_state::{State, StateCmd, StatePolicy};
use remu_types::{DifftestMismatchItem, TraceKind, TracerDyn};

use crate::CpuOption;
use crate::SimulatorInnerError;
use crate::SimulatorPolicy;
use crate::StatCmd;
use crate::StatGroup;

pub trait SimulatorCore<P: StatePolicy>: Sized {
    fn new(opt: CpuOption, tracer: TracerDyn, interrupt: Arc<AtomicBool>) -> Result<Self, String>;

    #[inline(always)]
    fn init(&mut self) {}

    /// Callback when a trace option is toggled via func. Upper layer calls this after applying the change.
    /// Default: no-op. Simulators (e.g. cosim) may open waveform file on first Wavetrace enable.
    #[inline(always)]
    fn on_trace_change(&mut self, kind: TraceKind, enabled: bool) {
        let _ = (kind, enabled);
    }

    fn state(&self) -> &State<P>;

    fn state_mut(&mut self) -> &mut State<P>;

    #[inline(always)]
    fn step_once<const TRACE: u64>(&mut self) -> Result<(), SimulatorInnerError> {
        let _ = TRACE;
        Ok(())
    }

    fn configure_capture(
        &mut self,
        _events: Option<Vec<crate::replay::Event>>,
        _wave: Option<crate::replay::WaveWindow>,
    ) {
    }

    fn finish_capture(&mut self) -> crate::replay::Capture {
        Default::default()
    }

    fn replay_error(&self) -> Option<&str> {
        None
    }

    fn model_id(&self) -> Option<&str> {
        None
    }

    fn cycle_count(&self) -> Option<u64> {
        None
    }

    /// Whether this boundary retired an instruction, including a terminating store.
    fn step_observed<const TRACE: u64>(&mut self) -> (bool, Result<(), SimulatorInnerError>) {
        let result = self.step_once::<TRACE>();
        (result.is_ok(), result)
    }

    /// Full RV32IMF boundary, including traps and terminating stores.
    fn step_recorded<const TRACE: u64>(
        &mut self,
    ) -> (crate::Retirement, Result<(), SimulatorInnerError>) {
        unreachable!("this backend does not support RV32IMF retirement records")
    }

    /// Execute up to `max` steps in one batch. Default: loop over `step_once`.
    /// Simulators may override to hoist per-step boundary work (e.g. the PC
    /// sync) out of the inner loop. Must behave identically to `max` calls of
    /// `step_once` (interrupt/exit checks included via each step's errors).
    #[inline(always)]
    fn run_batch<const TRACE: u64>(&mut self, max: usize) -> Result<(), SimulatorInnerError> {
        let mut i = 0;
        while i < max {
            self.step_once::<TRACE>()?;
            i += 1;
        }
        Ok(())
    }

    /// Take and clear observer events (MMIO, memory writes) from this step.
    /// Allows simulator to apply internal logic (e.g. cosim may merge/transform for difftest).
    #[inline(always)]
    fn take_observer_events(&mut self) -> Vec<ObserverEvent> {
        vec![]
    }

    #[inline(always)]
    fn sync_regs_from(&mut self, reg: &RiscvReg<P::ISA>) {
        // Default: no-op. Ref simulators (remu, spike) override to sync regs from DUT.
        let _ = reg;
    }

    /// Inject the device-driven interrupt lines sampled by the DUT.
    ///
    /// A reference model has no devices of its own, so the DUT is the only
    /// source of pending bits: it decides *when* a line is asserted, and every
    /// ref must observe the same bitmap at the same instruction. Injecting the
    /// bitmap (instead of the DUT's trap state) keeps the ref responsible for
    /// priority, cause encoding and the `mstatus` transition.
    ///
    /// Called every step; implementations that pay a real cost per call (e.g. an
    /// FFI hop) drop values identical to the previous one themselves.
    /// Default: no-op.
    #[inline(always)]
    fn sync_irq(&mut self, device_bits: u32) {
        let _ = device_bits;
    }

    #[inline(always)]
    fn regs_match(&self, dut_reg: &RiscvReg<P::ISA>) -> bool {
        self.regs_diff(dut_reg).is_empty()
    }

    #[inline(always)]
    fn regs_diff(&self, dut_reg: &RiscvReg<P::ISA>) -> Vec<DifftestMismatchItem> {
        let _ = (self, dut_reg);
        vec![]
    }

    #[inline(always)]
    fn state_exec(&mut self, subcmd: &StateCmd) -> Result<(), SimulatorInnerError> {
        let _ = (self, subcmd);
        Ok(())
    }

    /// Compare ref memory at `addr` with `dut_data`. Returns `None` if equal, else `Some(ref_bytes)` for diff report.
    /// Ref models (e.g. Spike) that do not expose state implement this via their own memory interface.
    #[inline(always)]
    fn mem_compare(&mut self, addr: usize, dut_data: &[u8]) -> Option<Box<[u8]>> {
        let _ = (addr, dut_data);
        None
    }
}

pub trait SimulatorDut: SimulatorCore<<Self as SimulatorDut>::Policy> {
    type Policy: SimulatorPolicy;
    #[inline(always)]
    fn set_breakpoint(&mut self, addr: u32) -> Result<(), SimulatorInnerError> {
        let _ = addr;
        Ok(())
    }

    #[inline(always)]
    fn del_breakpoint(&mut self, addr: u32) -> Result<(), SimulatorInnerError> {
        let _ = addr;
        Ok(())
    }

    /// Print all breakpoints via the tracer (e.g. list addresses). Default: no-op.
    #[inline(always)]
    fn print_breakpoints(&self) {
        // Default: no breakpoints to print.
    }

    /// Platform-specific statistics (e.g. counter readout, IPC). Each platform
    /// owns its own counters and derived values (cosim: the RTL's stats schema;
    /// remu: none — the default returns nothing). Filtering, evaluation and
    /// grouping/order are applied by the platform implementation; `Err` carries
    /// a user-facing message (unknown query, missing schema, build mismatch).
    #[inline(always)]
    fn platform_stats(&self, cmd: &StatCmd) -> Result<Vec<StatGroup>, String> {
        let _ = cmd;
        Ok(vec![])
    }
}

pub trait SimulatorRef<P: SimulatorPolicy>: SimulatorCore<P> {
    const ENABLE: bool;
}

impl<P: StatePolicy> SimulatorCore<P> for () {
    fn new(
        _opt: CpuOption,
        _tracer: TracerDyn,
        _interrupt: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        Ok(())
    }

    fn state(&self) -> &State<P> {
        unreachable!("state() must not be called when ref is () (ENABLE is false)")
    }

    fn state_mut(&mut self) -> &mut State<P> {
        unreachable!("state_mut() must not be called when ref is () (ENABLE is false)")
    }
}

impl<P: SimulatorPolicy> SimulatorRef<P> for () {
    const ENABLE: bool = false;
}
