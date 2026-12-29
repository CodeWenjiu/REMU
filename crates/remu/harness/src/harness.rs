//! A [`Harness`] never leaves the thread that
//! created it: the simulators it owns hold thread-affine state (the tracer is
//! `Rc`-based and cosim's DPI callbacks capture the instance address).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::monitor::RunMonitor;
use crate::{MonitorOptions, RunSnapshot};
use remu_isa::WordOps;
use remu_isa::isa::IsaDef;
use remu_simulator::Retirement;
use remu_simulator::{DifftestMismatchList, SimulatorError, SimulatorInnerError, TraceCmd};
use remu_state::StatePolicy;
use remu_state::bus::ObserverEvent;
use remu_types::{StatGroup, TraceKind, TracerDyn};

use crate::error::HarnessError;
use crate::func;
use crate::run_state::{HaltReason, RunOutcome, RunState};
use crate::stat_json;
use crate::{CpuOption, PlatformConfig, SimulatorCore, SimulatorDut, SimulatorRef};

/// One simulated machine: its DUT/ref pair plus the command state that drives
/// it (trace flags, breakpoints, run state).
pub struct Harness<C: PlatformConfig> {
    dut_model: <C as PlatformConfig>::Dut,
    ref_model: <C as PlatformConfig>::Ref,
    func: func::Func,
    interrupt: Arc<AtomicBool>,
    run_state: RunState,
    monitor: Option<Box<RunMonitor>>,
    tracer: TracerDyn,
}

impl<C: PlatformConfig> Harness<C> {
    pub fn new(
        opt: CpuOption,
        tracer: TracerDyn,
        interrupt: Arc<AtomicBool>,
    ) -> Result<Self, HarnessError> {
        let mut dut_model = C::Dut::new(opt.clone(), tracer.clone(), Arc::clone(&interrupt))
            .map_err(HarnessError::Init)?;
        let mut ref_model =
            C::Ref::new(opt, tracer.clone(), Arc::clone(&interrupt)).map_err(HarnessError::Init)?;
        <C::Dut as SimulatorCore<C::Policy>>::init(&mut dut_model);
        <C::Ref as SimulatorCore<C::Policy>>::init(&mut ref_model);
        Ok(Self {
            dut_model,
            ref_model,
            func: func::Func::new(),
            interrupt,
            run_state: RunState::Idle,
            monitor: None,
            tracer,
        })
    }

    #[inline(always)]
    pub fn run_state(&self) -> RunState {
        self.run_state
    }

    pub fn configure_run(&mut self, mut options: MonitorOptions) -> Result<(), HarnessError> {
        if let Some(expected) = &options.expected_model
            && self.dut_model.model_id() != Some(expected.as_str())
        {
            return Err(HarnessError::Stat(format!(
                "replay model mismatch: expected {expected}, got {:?}",
                self.dut_model.model_id()
            )));
        }
        if options.reset {
            self.dut_model
                .configure_capture(options.events.take(), options.wave.clone());
        }
        let mut monitor = RunMonitor::new(options);
        monitor.snapshot.fp_difftest =
            <C::Policy as StatePolicy>::ISA::HAS_F && <C::Ref as SimulatorRef<C::Policy>>::ENABLE;
        self.monitor = Some(Box::new(monitor));
        Ok(())
    }

    pub fn run_snapshot(&mut self) -> Option<RunSnapshot> {
        let monitor = self.monitor.as_deref()?;
        let mut snapshot = monitor.snapshot.clone();
        if monitor.options.reset {
            snapshot.capture = self.dut_model.finish_capture();
            if !snapshot.commits.is_multiple_of(256) {
                snapshot.digests.push(monitor.final_digest());
            }
        }
        if monitor.options.capture && self.run_state != RunState::Idle {
            snapshot.model_id = self.dut_model.model_id().map(str::to_owned);
            match self
                .dut_model
                .platform_stats(&remu_simulator::StatCmd::All)
                .and_then(|groups| stat_json::snapshot(&groups))
            {
                Ok(stats) => snapshot.stats = Some(stats),
                Err(error) => snapshot.stats_error = Some(error),
            }
        }
        Some(snapshot)
    }

    /// Route this machine's device console output to `console`.
    pub fn set_console(&self, console: Arc<dyn remu_state::Console>) {
        self.dut_model.state().bus.set_console(console);
    }

    const RECORD_DIFF: bool =
        <C::Policy as StatePolicy>::ISA::HAS_F && <C::Ref as SimulatorRef<C::Policy>>::ENABLE;

    #[inline(always)]
    fn step_once<const TRACE: u64>(&mut self) -> Result<(), SimulatorError> {
        if Self::RECORD_DIFF {
            let (record, result) = self.dut_model.step_recorded::<TRACE>();
            result.map_err(SimulatorError::Dut)?;
            return self.compare(false, Some(record));
        }
        self.dut_model
            .step_once::<TRACE>()
            .map_err(SimulatorError::Dut)?;
        self.compare(false, None)
    }

    #[inline(always)]
    fn compare(&mut self, count: bool, record: Option<Retirement>) -> Result<(), SimulatorError> {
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
                if count && let Some(m) = &mut self.monitor {
                    m.snapshot.mmio_syncs += 1;
                    if let Some(last) = m.snapshot.history.back_mut() {
                        last.comparison = "mmio_sync";
                    }
                }
                self.ref_model.sync_regs_from(&self.dut_model.state().reg);
                return Ok(());
            }
            let records = if let Some(actual) = record.filter(|_| Self::RECORD_DIFF) {
                let (expected, result) = self.ref_model.step_recorded::<0>();
                result.map_err(SimulatorError::Ref)?;
                Some((expected, actual))
            } else {
                self.ref_model
                    .step_once::<0>()
                    .map_err(SimulatorError::Ref)?;
                None
            };
            if count && let Some(m) = &mut self.monitor {
                m.snapshot.compared += 1;
                if let Some(last) = m.snapshot.history.back_mut() {
                    last.comparison = "compared";
                }
            }
            let mut diff = self.ref_model.regs_diff(&self.dut_model.state().reg);
            if let Some((expected, actual)) = records {
                expected.diff(&actual, &mut diff);
            }
            if !diff.is_empty() {
                return Err(SimulatorError::Difftest(DifftestMismatchList(diff)));
            }
        }
        Ok(())
    }

    pub fn func_exec(&mut self, subcmd: &remu_simulator::FuncCmd) {
        self.func.execute(subcmd);
        if let remu_simulator::FuncCmd::Trace { subcmd: trace } = subcmd {
            let (kind, enabled) = match trace {
                TraceCmd::Instruction { enable } => (TraceKind::Instruction, *enable),
                TraceCmd::WaveForm { enable } => (TraceKind::Wavetrace, *enable),
            };
            self.dut_model.on_trace_change(kind, enabled);
        }
    }

    pub fn state_exec(&mut self, subcmd: &remu_state::StateCmd) -> Result<(), HarnessError> {
        self.dut_model
            .state_exec(subcmd)
            .map_err(SimulatorError::Dut)
            .map_err(HarnessError::from)
    }

    pub fn ref_state_exec(&mut self, subcmd: &remu_state::StateCmd) -> Result<(), HarnessError> {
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

    fn stat_groups(
        &self,
        subcmd: &remu_simulator::StatCmd,
    ) -> Result<Vec<StatGroup>, HarnessError> {
        self.dut_model
            .platform_stats(subcmd)
            .map_err(HarnessError::Stat)
    }

    pub fn stat_exec(&mut self, args: &remu_simulator::StatArgs) -> Result<(), HarnessError> {
        let (subcmd, json) = match &args.output {
            Some(remu_simulator::StatOutput::Json { path, query }) => (
                remu_simulator::StatCmd::from_query(query.as_deref()),
                Some(path.as_path()),
            ),
            None => (
                remu_simulator::StatCmd::from_query(args.query.as_deref()),
                None,
            ),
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
        if let RunState::Exited(code) = self.run_state {
            return Ok(RunOutcome::ProgramExit(code));
        }
        self.run_state = RunState::Running;
        let mut trace = self.func.trace.flags.bits();
        if self
            .monitor
            .as_ref()
            .is_some_and(|m| m.options.wave.is_some())
        {
            trace |= TraceKind::Wavetrace.bit();
        }
        let result = match trace {
            0 => self.run_steps_impl::<0>(max_steps),
            1 => self.run_steps_impl::<1>(max_steps),
            2 => self.run_steps_impl::<2>(max_steps),
            3 => self.run_steps_impl::<3>(max_steps),
            _ => self.run_steps_impl::<0>(max_steps),
        };
        self.run_state = match &result {
            Ok(RunOutcome::ProgramExit(code)) => RunState::Exited(*code),
            Ok(RunOutcome::Stopped(reason)) => RunState::Halted(*reason),
            Ok(RunOutcome::Done) => RunState::Halted(HaltReason::StepLimit),
            Err(HarnessError::Simulator(SimulatorError::Difftest(_))) => {
                RunState::Halted(HaltReason::Difftest)
            }
            Err(HarnessError::Simulator(SimulatorError::Dut(SimulatorInnerError::Stalled))) => {
                RunState::Halted(HaltReason::Watchdog)
            }
            Err(_) => RunState::Halted(HaltReason::Error),
        };
        result
    }

    #[inline(always)]
    fn run_steps_impl<const TRACE: u64>(
        &mut self,
        max_steps: Option<usize>,
    ) -> Result<RunOutcome, HarnessError> {
        if let Some(monitor) = &self.monitor {
            let start = std::time::Instant::now();
            let result = if Self::RECORD_DIFF || monitor.options.capture {
                self.run_monitored::<TRACE, true>(max_steps, start)
            } else {
                self.run_monitored::<TRACE, false>(max_steps, start)
            };
            let m = self.monitor.as_mut().unwrap();
            m.snapshot.elapsed += start.elapsed();
            if m.options.capture {
                Self::capture_mismatch(&mut m.snapshot, &result);
            }
            return result;
        }
        let batch = 1024;
        let mut steps = 0usize;
        loop {
            if self.interrupt.load(Ordering::Relaxed) {
                self.interrupt.store(false, Ordering::Relaxed);
                return Ok(RunOutcome::Stopped(HaltReason::User));
            }
            if max_steps.is_some_and(|limit| steps >= limit) {
                return Ok(RunOutcome::Stopped(HaltReason::StepLimit));
            }
            let to_run = max_steps
                .map(|limit| (limit - steps).min(batch))
                .unwrap_or(batch);
            if <C::Ref as SimulatorRef<C::Policy>>::ENABLE {
                // Difftest mode: the ref model must follow each DUT step, so
                // step one at a time.
                for _ in 0..to_run {
                    if let Err(e) = self.step_once::<TRACE>() {
                        return self.stop_reason(e);
                    }
                    steps += 1;
                }
            } else {
                // No ref/difftest: give the simulator a whole batch so it can
                // hoist per-step boundary work (PC sync) out of its hot loop.
                if let Err(e) = self.dut_model.run_batch::<TRACE>(to_run) {
                    return self.stop_reason(SimulatorError::Dut(e));
                }
                steps += to_run;
            }
        }
    }

    fn capture_mismatch(m: &mut RunSnapshot, result: &Result<RunOutcome, HarnessError>) {
        if m.mismatch.is_none()
            && let Err(HarnessError::Simulator(SimulatorError::Difftest(diff))) = result
        {
            m.mismatch = Some(serde_json::json!({
                "commits": m.commits, "cycle": m.cycles, "last_pc": m.last_pc,
                "pc": m.boundary_pc, "instruction":m.instruction,
                "fields": diff.0.iter().map(|item| serde_json::json!({
                    "group": item.group.to_string(), "name": item.name,
                    "expected": item.ref_val.to_string(), "actual": item.dut_val.to_string(),
                })).collect::<Vec<_>>()
            }));
        }
    }

    fn stop_reason(&self, error: SimulatorError) -> Result<RunOutcome, HarnessError> {
        match error {
            SimulatorError::Dut(SimulatorInnerError::ProgramExit(code)) => {
                Ok(RunOutcome::ProgramExit(code))
            }
            SimulatorError::Dut(SimulatorInnerError::BreakpointHit(pc)) => {
                Ok(RunOutcome::Stopped(HaltReason::Breakpoint(pc)))
            }
            SimulatorError::Dut(SimulatorInnerError::Interrupted)
            | SimulatorError::Ref(SimulatorInnerError::Interrupted) => {
                self.interrupt.store(false, Ordering::Relaxed);
                Ok(RunOutcome::Stopped(HaltReason::User))
            }
            e => Err(e.into()),
        }
    }

    fn run_monitored<const TRACE: u64, const RECORD: bool>(
        &mut self,
        max_steps: Option<usize>,
        start: std::time::Instant,
    ) -> Result<RunOutcome, HarnessError> {
        let mut steps = 0;
        self.monitor.as_mut().unwrap().snapshot.cycles = self.dut_model.cycle_count();
        loop {
            let m = self.monitor.as_mut().unwrap();
            if let Some(limit) = m.budget(start) {
                return Ok(RunOutcome::Stopped(HaltReason::Budget(limit)));
            }
            if max_steps == Some(steps) {
                return Ok(RunOutcome::Stopped(HaltReason::StepLimit));
            }
            if self.interrupt.load(Ordering::Relaxed) {
                return self.stop_reason(SimulatorError::Dut(SimulatorInnerError::Interrupted));
            }
            let pc = self.dut_model.state().reg.pc.to_u64();
            let (retired, result, record) = if RECORD {
                let (record, result) = self.dut_model.step_recorded::<TRACE>();
                (record.retired, result, Some(record))
            } else {
                let (retired, result) = self.dut_model.step_observed::<TRACE>();
                (retired, result, None)
            };
            m.snapshot.cycles = self.dut_model.cycle_count();
            m.snapshot.boundary_pc = Some(pc);
            if m.options.expected_model.is_some()
                && let Some(e) = self.dut_model.replay_error()
            {
                return Err(HarnessError::Stat(e.to_owned()));
            }
            if let Some(last) = record {
                m.snapshot.instruction =
                    (last.trap.is_none_or(|cause| cause >> 31 == 0)).then_some(last.inst);
            }
            if retired {
                m.record(pc, record);
                if let Some(expected) = &m.options.digests
                    && m.snapshot.commits.is_multiple_of(256)
                    && expected.get(m.snapshot.digests.len() - 1) != m.snapshot.digests.last()
                {
                    return Err(HarnessError::Stat(format!(
                        "replay digest diverged at commit {}, PC {pc:#x}",
                        m.snapshot.commits
                    )));
                }
                if matches!(result, Err(SimulatorInnerError::ProgramExit(_)))
                    && let Some(last) = m.snapshot.history.back_mut()
                {
                    last.comparison = "program_exit";
                }
            }
            if let Err(e) = result
                .map_err(SimulatorError::Dut)
                .and_then(|_| self.compare(retired, record))
            {
                return self.stop_reason(e);
            }
            steps += 1;
        }
    }
}
