remu_macro::mod_pub!(prelude);
remu_macro::mod_pub!(crate, flow);
remu_macro::mod_prv!(error, func, run_state, isa_dispatch, stat_json);

pub use error::{ErrorStyle, HarnessError};
pub use flow::{HarnessOption, HarnessPolicy};
pub use isa_dispatch::RemuIsaKind;
pub use remu_simulator::{
    FuncCmd, PlatformConfig, SimulatorCore, SimulatorDut, SimulatorOption, SimulatorRef, StatArgs,
    StatCmd, StatOutput,
};
pub use remu_simulator_nzea::SimulatorNzea;
pub use remu_simulator_remu::SimulatorRemu;
pub use remu_simulator_spike::SimulatorSpike;
pub use remu_state::StateCmd;
pub use run_state::{RunOutcome, RunState};

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use remu_simulator::{DifftestMismatchList, SimulatorError, SimulatorInnerError, TraceCmd};
use remu_state::bus::ObserverEvent;
use remu_types::{StatGroup, TraceKind, TracerDyn};

pub struct Harness<C: PlatformConfig> {
    dut_model: <C as PlatformConfig>::Dut,
    ref_model: <C as PlatformConfig>::Ref,
    func: func::Func,
    interrupt: Arc<AtomicBool>,
    run_state: RunState,
    tracer: TracerDyn,
}

impl<C: PlatformConfig> Harness<C> {
    pub fn new(opt: HarnessOption, tracer: TracerDyn, interrupt: Arc<AtomicBool>) -> Self {
        let mut dut_model = C::create_dut(&opt.sim, tracer.clone(), Arc::clone(&interrupt));
        let mut ref_model = C::create_ref(&opt.sim, tracer.clone(), Arc::clone(&interrupt));
        <C::Dut as remu_simulator::SimulatorCore<C::Policy>>::init(&mut dut_model);
        <C::Ref as remu_simulator::SimulatorCore<C::Policy>>::init(&mut ref_model);
        Self {
            dut_model,
            ref_model,
            func: func::Func::new(),
            interrupt,
            run_state: RunState::Idle,
            tracer,
        }
    }

    #[inline(always)]
    pub fn run_state(&self) -> RunState {
        self.run_state
    }

    #[inline(always)]
    fn step_once<const TRACE: u64>(&mut self) -> Result<(), SimulatorError> {
        self.dut_model
            .step_once::<TRACE>()
            .map_err(SimulatorError::Dut)?;
        if <C::Ref as SimulatorRef<C::Policy>>::ENABLE {
            // Interrupts are external inputs: the DUT owns the device pending
            // bits, the ref only observes them. Push the sampled bitmap before
            // the ref steps so both take the same trap at the same instruction.
            // Duplicate values are dropped by the sink.
            let irq = self.dut_model.state().irq_device_bits();
            self.ref_model.sync_irq(irq);
            let events = self.dut_model.take_observer_events();
            let need_sync = events
                .iter()
                .any(|e| matches!(e, ObserverEvent::MmioAccess));
            if need_sync {
                self.ref_model.sync_regs_from(&self.dut_model.state().reg);
                return Ok(());
            }
            self.ref_model
                .step_once::<0>()
                .map_err(SimulatorError::Ref)?;
            let diff = self.ref_model.regs_diff(&self.dut_model.state().reg);
            if !diff.is_empty() {
                return Err(SimulatorError::Difftest(DifftestMismatchList(diff)));
            }
        }
        Ok(())
    }

    pub fn func_exec(&mut self, subcmd: &FuncCmd) {
        self.func.execute(subcmd);
        if let FuncCmd::Trace { subcmd: trace } = subcmd {
            let (kind, enabled) = match trace {
                TraceCmd::Instruction { enable } => (TraceKind::Instruction, *enable),
                TraceCmd::WaveForm { enable } => (TraceKind::Wavetrace, *enable),
            };
            self.dut_model.on_trace_change(kind, enabled);
        }
    }

    pub fn state_exec(&mut self, subcmd: &StateCmd) -> Result<(), HarnessError> {
        self.dut_model
            .state_exec(subcmd)
            .map_err(SimulatorError::Dut)
            .map_err(HarnessError::from)
    }

    pub fn ref_state_exec(&mut self, subcmd: &StateCmd) -> Result<(), HarnessError> {
        self.ref_model
            .state_exec(subcmd)
            .map_err(SimulatorError::Ref)
            .map_err(HarnessError::from)
    }

    #[inline(always)]
    pub fn set_breakpoint(&mut self, addr: u32) -> Result<(), HarnessError> {
        self.dut_model
            .set_breakpoint(addr)
            .map_err(SimulatorError::Dut)
            .map_err(HarnessError::from)
    }

    #[inline(always)]
    pub fn del_breakpoint(&mut self, addr: u32) -> Result<(), HarnessError> {
        self.dut_model
            .del_breakpoint(addr)
            .map_err(SimulatorError::Dut)
            .map_err(HarnessError::from)
    }

    #[inline(always)]
    pub fn print_breakpoints(&self) {
        self.dut_model.print_breakpoints();
    }

    fn stat_groups(&self, subcmd: &StatCmd) -> Result<Vec<StatGroup>, HarnessError> {
        self.dut_model
            .platform_stats(subcmd)
            .map_err(HarnessError::Stat)
    }

    pub fn stat_exec(&mut self, args: &StatArgs) -> Result<(), HarnessError> {
        let (subcmd, json) = match &args.output {
            Some(StatOutput::Json { path, query }) => {
                (StatCmd::from_query(query.as_deref()), Some(path.as_path()))
            }
            None => (StatCmd::from_query(args.query.as_deref()), None),
        };
        let groups = self.stat_groups(&subcmd)?;
        match json {
            Some(path) => stat_json::write(path, &groups).map_err(HarnessError::Stat),
            None => {
                self.tracer.borrow().stat_output(&groups);
                Ok(())
            }
        }
    }

    pub fn run_steps(&mut self, max_steps: Option<usize>) -> Result<RunOutcome, HarnessError> {
        const BATCH: usize = 1024;
        if self.run_state == RunState::Exit {
            return Ok(RunOutcome::Done);
        }
        let trace = self.func.trace.flags.bits();
        match trace {
            0 => self.run_steps_impl::<0>(max_steps, BATCH),
            1 => self.run_steps_impl::<1>(max_steps, BATCH),
            2 => self.run_steps_impl::<2>(max_steps, BATCH),
            3 => self.run_steps_impl::<3>(max_steps, BATCH),
            _ => self.run_steps_impl::<0>(max_steps, BATCH),
        }
    }

    #[inline(always)]
    fn run_steps_impl<const TRACE: u64>(
        &mut self,
        max_steps: Option<usize>,
        batch: usize,
    ) -> Result<RunOutcome, HarnessError> {
        let mut steps = 0usize;
        loop {
            if self.interrupt.load(Ordering::Relaxed) {
                self.interrupt.store(false, Ordering::Relaxed);
                return Err(HarnessError::Interrupted);
            }
            if max_steps.map_or(false, |limit| steps >= limit) {
                return Ok(RunOutcome::Done);
            }
            let to_run = max_steps
                .map(|limit| (limit - steps).min(batch))
                .unwrap_or(batch);
            if <C::Ref as SimulatorRef<C::Policy>>::ENABLE {
                // Difftest mode: the ref model must follow each DUT step, so
                // step one at a time.
                for _ in 0..to_run {
                    match self.step_once::<TRACE>() {
                        Ok(()) => {
                            steps += 1;
                        }
                        Err(SimulatorError::Dut(SimulatorInnerError::ProgramExit(exit_code))) => {
                            self.run_state = RunState::Exit;
                            return Ok(RunOutcome::ProgramExit(exit_code));
                        }
                        Err(SimulatorError::Dut(SimulatorInnerError::Interrupted))
                        | Err(SimulatorError::Ref(SimulatorInnerError::Interrupted)) => {
                            return Err(HarnessError::Interrupted);
                        }
                        Err(e) => return Err(HarnessError::from(e)),
                    }
                }
            } else {
                // No ref/difftest: give the simulator a whole batch so it can
                // hoist per-step boundary work (PC sync) out of its hot loop.
                match self.dut_model.run_batch::<TRACE>(to_run) {
                    Ok(()) => {
                        steps += to_run;
                    }
                    Err(SimulatorInnerError::ProgramExit(exit_code)) => {
                        self.run_state = RunState::Exit;
                        return Ok(RunOutcome::ProgramExit(exit_code));
                    }
                    Err(SimulatorInnerError::Interrupted) => {
                        return Err(HarnessError::Interrupted);
                    }
                    Err(e) => return Err(HarnessError::from(SimulatorError::Dut(e))),
                }
            }
        }
    }
}
