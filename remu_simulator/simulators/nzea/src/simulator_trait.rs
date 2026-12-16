//! Nzea simulator: DPI bus_read/bus_write dispatch via global pointer; lifecycle only at init/drop.
//! Supports multiple ISAs (riscv32i, riscv32im); the model is selected by the Policy's ISA.

use std::ffi::{CString, c_void};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use dlopen2::wrapper::Container;

use remu_state::{State, StateCmd, StateError, StatePolicy};
use remu_types::{ExitCode, TraceFlags, TraceKind, TracerDyn};

use remu_simulator::replay::{Capture, Event, EventLog, Input, WaveWindow};
use remu_simulator::{
    BreakpointErrorKind, CpuOption, SimulatorCore, SimulatorDut, SimulatorInnerError,
    SimulatorPolicy, StatCmd, StatEntry, StatGroup, from_state_error,
};

use remu_state::bus::{BusError, DeviceKind, ObserverEvent};

use crate::NzeaApi;
use crate::NzeaIsa;
use crate::Watchdog;
use crate::stat_schema::StatSchema;
use crate::{CommitMsg, clear_nzea, set_nzea};
use crate::{NzeaBuild, ensure_nzea_loaded, get_nzea_fns};
use remu_isa::WordOps;
use remu_isa::Xlen;
use remu_isa::isa::IsaDef;
use remu_isa::isa::reg::{Csr as CsrKind, FpState, RegAccess};
use remu_simulator::{FpTrace, Retirement};

/// True after the first time wavetrace is enabled in this process; then we do not open trace.fst again,
/// so a later run with wavetrace off does not overwrite the file.
static WAVETRACE_FILE_OPENED: AtomicBool = AtomicBool::new(false);

/// Collects nzea RTL stat_* counters streamed from `nzea_iter_stats` via callback.
#[derive(Default)]
struct StatCollector {
    /// Signal name → assembled value (for derived-rule lookups and display).
    raw: std::collections::HashMap<String, u64>,
    /// Signal name → actual RTL width, cross-checked against the schema.
    width: std::collections::HashMap<String, u32>,
}

/// C callback: record one stat_* counter into the [`StatCollector`] behind `userdata`.
/// # Safety
/// `userdata` must point to a live `StatCollector` for the duration of the enumeration.
unsafe extern "C" fn collect_stat_cb(
    name: *const std::ffi::c_char,
    lo: u32,
    hi: u32,
    width: u32,
    userdata: *mut std::ffi::c_void,
) {
    let collector = unsafe { &mut *(userdata as *mut StatCollector) };
    let name = unsafe { std::ffi::CStr::from_ptr(name) }
        .to_string_lossy()
        .into_owned();
    let value = crate::assemble_stat_value(lo, hi, width);
    collector.raw.insert(name.clone(), value);
    collector.width.insert(name, width);
}

/// Trap CSRs reported by the `trap_state` DPI.
#[derive(Clone, Copy)]
struct TrapCsrs {
    mepc: u32,
    mcause: u32,
    mstatus: u32,
}

/// A trap whose instruction effects are already applied; its CSR side effects
/// and redirect become the next (non-retiring) step.
#[derive(Clone, Copy)]
struct QueuedTrap<W> {
    target: W,
    csrs: TrapCsrs,
}

/// Apply one commit to the shadow state. A trap's CSR side effects and redirect
/// are returned for the next step: the RTL takes the trap when the instruction
/// retires, while the reference model polls before its next instruction.
fn apply_commit_to_state<P: StatePolicy>(
    state: &mut State<P>,
    msg: &CommitMsg<<P::ISA as IsaDef>::XLEN>,
    trap: Option<TrapCsrs>,
    mret_mstatus: Option<u32>,
) -> Option<QueuedTrap<<P::ISA as IsaDef>::XLEN>>
where
    P::ISA: NzeaIsa,
{
    if msg.csr_valid
        && let Some(csr) = CsrKind::from_repr(msg.csr_addr)
    {
        // remu's CSR model is 32-bit wide (the difftest CSR protocol is);
        // an RV64 CSR value keeps its low word here.
        state.reg.csr.write(csr, msg.csr_data.to_u32());
    }
    if let Some(mstatus) = mret_mstatus {
        state.reg.csr.write(CsrKind::Mstatus, mstatus);
    }
    if msg.gpr_addr < 32 && msg.gpr_addr != 0 {
        state.reg.gpr.raw_write(msg.gpr_addr as usize, msg.gpr_data);
    }
    match trap {
        // Park the shadow on the architectural next PC the instruction
        // computed; the trap CSRs and redirect are applied on the next step
        // (see `step_once`).
        Some(csrs) => {
            *state.reg.pc = <<P::ISA as IsaDef>::XLEN>::from_u64(u64::from(csrs.mepc));
            Some(QueuedTrap {
                target: msg.next_pc,
                csrs,
            })
        }
        None => {
            *state.reg.pc = msg.next_pc;
            None
        }
    }
}

fn apply_queued_trap<P: StatePolicy>(
    state: &mut State<P>,
    trap: QueuedTrap<<P::ISA as IsaDef>::XLEN>,
) {
    state.reg.csr.write(CsrKind::Mepc, trap.csrs.mepc);
    state.reg.csr.write(CsrKind::Mcause, trap.csrs.mcause);
    state.reg.csr.write(CsrKind::Mstatus, trap.csrs.mstatus);
    *state.reg.pc = trap.target;
}

#[derive(Default)]
struct FpRecord {
    last: Retirement,
    fcsr: u8,
    fs: u32,
}

pub struct SimulatorNzea<P, const IS_DUT: bool>
where
    P: SimulatorPolicy + 'static,
    P::ISA: NzeaIsa,
{
    state: State<P>,
    sim_ptr: *mut c_void,
    /// C string for model key (`core|tile` + ISA); kept alive for FFI calls.
    model_c: CString,
    /// Function table loaded from libnzea.so
    fns: &'static Container<NzeaApi>,
    tracer: TracerDyn,
    /// Commits streamed from the RTL, typed by the ISA word (`u32`/`u64`).
    fp_record: Option<FpRecord>,
    last: Retirement,
    commit_buffer: Vec<CommitMsg<<P::ISA as IsaDef>::XLEN>>,
    /// Latest device interrupt lines reported by the RTL (`irq_lines` DPI).
    live_irq: u32,
    /// Trap CSRs reported for the commit currently being drained.
    trap_csrs: Option<TrapCsrs>,
    /// `mstatus` reported by an `mret`, applied with the mret's commit.
    mret_mstatus: Option<u32>,
    /// Trap whose instruction effects are already applied; drained as the next
    /// non-retiring step.
    queued_trap: Option<QueuedTrap<<P::ISA as IsaDef>::XLEN>>,
    interrupt: Arc<std::sync::atomic::AtomicBool>,
    /// Whether the last committed instruction accessed an MMIO device.
    last_commit_is_mmio: bool,
    /// Optional deadlock watchdog; fed on every committed instruction.
    watchdog: Option<Watchdog>,
    /// Breakpoint PCs; no duplicates.
    breakpoints: Vec<u32>,
    /// When true: on breakpoint hit, apply normally. When false: return BreakpointHit. Toggles on each hit.
    breakpoint_apply_next: bool,
    /// Set when DPI bus_write hits sifive_test_finisher; consumed by step_once.
    pending_exit_code: Option<ExitCode>,
    /// Set when a DPI access fails for a reason other than program exit (unmapped
    /// MMIO, unsupported width); consumed by step_once and reported, never dropped.
    pending_bus_error: Option<Box<BusError>>,
    /// Total clock cycles executed (each cycle() = one clock).
    pub(crate) cycle_count: u64,
    pub(crate) events: Option<Box<EventLog>>,
    wave: Option<WaveWindow>,
    /// A design that streams no commits — an external subject — is stepped by
    /// the clock: one `step` is one cycle, and the watchdog feeds on cycles
    /// instead of on retired instructions.
    free_running: bool,
    /// The RTL's stats declaration (`<Design>.stats.toml` next to `filelist.f`),
    /// loaded once per model build/load. `Ok(None)` = this build exposes no
    /// stats; `Err` = the file is present but unusable. Both are reported when
    /// statistics are requested, never at startup.
    schema: Result<Option<StatSchema>, String>,
}

impl<P, const IS_DUT: bool> SimulatorCore<P> for SimulatorNzea<P, IS_DUT>
where
    P: SimulatorPolicy + 'static,
    P::ISA: NzeaIsa,
{
    fn new(
        opt: CpuOption,
        tracer: TracerDyn,
        interrupt: Arc<std::sync::atomic::AtomicBool>,
    ) -> Self {
        let backend_args = opt
            .backend_args()
            .unwrap_or_else(|e| panic!("invalid --sim-opt: {e}"));
        let target = backend_args
            .get("target")
            .map(|s| {
                s.parse::<crate::NzeaTarget>()
                    .unwrap_or_else(|e| panic!("invalid --sim-opt nzea.target: {e}"))
            })
            .unwrap_or_default();
        let watchdog_spec = backend_args.get("watchdog");
        let isa_str = <P::ISA as IsaDef>::ISA_STR;
        let build = NzeaBuild::new(&opt, &target, isa_str)
            .unwrap_or_else(|e| panic!("invalid nzea build: {e}"));
        let xlen_bits = <<P::ISA as IsaDef>::XLEN as Xlen>::BITS;
        let model_key = build.model_key(target.as_str(), isa_str);
        let model_c = CString::new(model_key.as_str()).expect("nzea model key contains null");

        if let Err(e) = ensure_nzea_loaded(&target, isa_str, xlen_bits, &build) {
            panic!(
                "nzea .so load failed for {}:{}: {e}",
                target.as_str(),
                isa_str
            );
        }
        let fns = get_nzea_fns(target.as_str(), isa_str, &build);
        let sim_ptr = unsafe { fns.create(model_c.as_ptr() as *const i8) };
        assert!(
            !sim_ptr.is_null(),
            "nzea_create failed for model {}",
            model_key
        );

        // The design answers the CLINT window itself, external designs
        // included: the platform's time base is RTL everywhere, so a program's
        // second does not depend on the host's clock.
        let state = State::new_with_externally_implemented_devices(
            opt.state.clone(),
            tracer.clone(),
            IS_DUT,
            &[DeviceKind::Clint],
        );
        let watchdog = Watchdog::from_spec(watchdog_spec, Arc::clone(&interrupt))
            .unwrap_or_else(|e| panic!("invalid --sim-opt for nzea: {e}"));
        // The RTL's stats declaration is written by the same dump that produced
        // the model, next to `filelist.f`. Load it once here (handoff R1).
        let schema = StatSchema::load(
            &crate::verilog_dir(target.as_str(), isa_str, build.slug()),
            target.top_module(),
        );
        Self {
            state,
            sim_ptr,
            model_c,
            fns,
            tracer,
            fp_record: None,
            last: Retirement::default(),
            commit_buffer: Vec::new(),
            live_irq: 0,
            trap_csrs: None,
            mret_mstatus: None,
            queued_trap: None,
            interrupt,
            last_commit_is_mmio: false,
            watchdog,
            breakpoints: Vec::new(),
            breakpoint_apply_next: false,
            pending_exit_code: None,
            pending_bus_error: None,
            free_running: target.subject().is_some(),
            cycle_count: 0,
            events: None,
            wave: None,
            schema,
        }
    }

    fn init(&mut self) {
        set_nzea(self as *mut Self);
        let model_ptr = self.model_c.as_ptr();
        unsafe {
            self.fns.set_reset(self.sim_ptr, model_ptr, 1);
            for _ in 0..100 {
                self.fns.set_clock(self.sim_ptr, model_ptr, 0);
                self.fns.eval(self.sim_ptr, model_ptr);
                self.fns.set_clock(self.sim_ptr, model_ptr, 1);
                self.fns.eval(self.sim_ptr, model_ptr);
            }
            if P::ISA::HAS_F {
                self.fns.set_clock(self.sim_ptr, model_ptr, 0);
                self.fns.eval(self.sim_ptr, model_ptr);
            }
            self.fns.set_reset(self.sim_ptr, model_ptr, 0);
        }
        // Waveform file is opened in on_trace_change() when Wavetrace is first enabled,
        // so a run with wavetrace disabled does not overwrite an existing trace.fst.
    }

    fn state(&self) -> &State<P> {
        &self.state
    }

    fn state_mut(&mut self) -> &mut State<P> {
        &mut self.state
    }

    fn take_observer_events(&mut self) -> Vec<ObserverEvent> {
        if self.last_commit_is_mmio {
            vec![ObserverEvent::MmioAccess]
        } else {
            vec![]
        }
    }

    fn step_once<const TRACE: u64>(&mut self) -> Result<(), SimulatorInnerError> {
        self.step_inner::<TRACE, false>()
    }

    fn configure_capture(&mut self, events: Option<Vec<Event>>, wave: Option<WaveWindow>) {
        self.events = Some(Box::new(EventLog::new(events)));
        self.wave = wave;
    }

    fn finish_capture(&mut self) -> Capture {
        if self.wave.is_some() {
            unsafe {
                self.fns.trace_close(self.sim_ptr);
            }
        }
        self.events
            .as_ref()
            .map(|log| log.captured.clone())
            .unwrap_or_default()
    }

    fn replay_error(&self) -> Option<&str> {
        self.events.as_ref()?.captured.error.as_deref()
    }

    fn model_id(&self) -> Option<&str> {
        self.model_c.to_str().ok()
    }

    fn cycle_count(&self) -> Option<u64> {
        Some(self.cycle_count)
    }

    fn step_observed<const TRACE: u64>(&mut self) -> (bool, Result<(), SimulatorInnerError>) {
        let instruction = !self.free_running && self.queued_trap.is_none();
        let result = self.step_once::<TRACE>();
        let committed_exit = matches!(result, Err(SimulatorInnerError::ProgramExit(_)))
            && !self.commit_buffer.is_empty();
        let retired = result.is_ok() && (!P::ISA::HAS_F || self.last.retired);
        (instruction && (retired || committed_exit), result)
    }

    fn step_recorded<const TRACE: u64>(&mut self) -> (Retirement, Result<(), SimulatorInnerError>) {
        self.last = Retirement::default();
        let instruction = !self.free_running && self.queued_trap.is_none();
        if instruction && !P::ISA::HAS_F {
            self.last.inst = self
                .state
                .bus
                .peek_memory_32(self.state.reg.pc.to_usize())
                .unwrap_or_default();
        }
        let result = self.step_inner::<TRACE, true>();
        let committed_exit = matches!(result, Err(SimulatorInnerError::ProgramExit(_)))
            && !self.commit_buffer.is_empty();
        let retired = instruction
            && (committed_exit || result.is_ok() && (!P::ISA::HAS_F || self.last.retired));
        let mut record = self.last;
        if retired
            && result.is_err()
            && let Some(fp) = &self.fp_record
        {
            record = fp.last;
        }
        record.retired = retired;
        (record, result)
    }

    /// Keep the batch's contract (retired instructions, not boundaries): a
    /// queued trap is drained by a step that reuses no instruction slot.
    fn run_batch<const TRACE: u64>(
        &mut self,
        max: usize,
    ) -> Result<(), remu_simulator::SimulatorInnerError> {
        if self.free_running {
            for _ in 0..max {
                self.step_once::<TRACE>()?;
            }
            return Ok(());
        }
        let mut retired = 0;
        while retired < max {
            let (committed, result) = self.step_observed::<TRACE>();
            result?;
            if committed {
                retired += 1;
            }
        }
        Ok(())
    }

    fn state_exec(&mut self, subcmd: &StateCmd) -> Result<(), SimulatorInnerError> {
        self.state.execute(subcmd).map_err(from_state_error)?;
        Ok(())
    }

    fn on_trace_change(&mut self, kind: TraceKind, enabled: bool) {
        if IS_DUT
            && kind == TraceKind::Wavetrace
            && enabled
            && WAVETRACE_FILE_OPENED
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
                .is_ok()
        {
            let trace_path = Self::trace_path();
            let path_c = CString::new(trace_path.to_string_lossy().as_ref()).unwrap();
            unsafe {
                self.fns
                    .trace_open(self.sim_ptr, self.model_c.as_ptr(), path_c.as_ptr());
            }
        }
    }
}

impl<P, const IS_DUT: bool> SimulatorNzea<P, IS_DUT>
where
    P: SimulatorPolicy + 'static,
    P::ISA: NzeaIsa,
{
    fn step_inner<const TRACE: u64, const RECORD: bool>(
        &mut self,
    ) -> Result<(), remu_simulator::SimulatorInnerError> {
        // NZEA must be updated before each step: when set_nzea runs in init(), dut_model is still
        // a local in Node::new; it is then moved into the harness's node list and the old address
        // becomes invalid. In step_once, self is the final location, so we must set it again.
        set_nzea(self as *mut Self);
        // The ref polls before its instruction, so it must see the interrupt
        // lines as of the boundary before this step: publish the value the RTL
        // reported up to the end of the previous step.
        self.state.irq_sample(self.live_irq);

        // A trap is taken at retirement in the RTL but is a separate,
        // non-retiring boundary for the ref. Applying it here (without
        // advancing the RTL) keeps both sides on the same instruction.
        if let Some(trap) = self.queued_trap.take() {
            if P::ISA::HAS_F {
                self.last = Retirement {
                    pc: trap.csrs.mepc,
                    trap: Some(trap.csrs.mcause),
                    ..Default::default()
                };
            }
            apply_queued_trap(&mut self.state, trap);
            self.last_commit_is_mmio = false;
            return Ok(());
        }

        if self.free_running {
            self.cycle::<TRACE>();
            if let Some(ec) = self.pending_exit_code.take() {
                return Err(SimulatorInnerError::ProgramExit(ec));
            }
            if let Some(e) = self.pending_bus_error.take() {
                return Err(from_state_error(StateError::BusError(e)));
            }
            if let Some(ref wd) = self.watchdog {
                wd.feed(self.cycle_count);
            }
            if self.cycle_count.is_multiple_of(1024)
                && let Some(err) = self.take_stop()
            {
                return Err(err);
            }
            return Ok(());
        }
        let mut cycle_count: u64 = 0;
        while self.commit_buffer.is_empty() {
            if let Some(ec) = self.pending_exit_code.take() {
                return Err(SimulatorInnerError::ProgramExit(ec));
            }
            if let Some(e) = self.pending_bus_error.take() {
                return Err(from_state_error(StateError::BusError(e)));
            }
            self.cycle::<TRACE>();
            if P::ISA::HAS_F && self.commit_buffer.is_empty() && self.fp_record.is_some() {
                self.last_commit_is_mmio = false;
                if let Some(csrs) = self.trap_csrs.take() {
                    let target =
                        <P::ISA as IsaDef>::XLEN::from_u64(self.state.reg.csr.mtvec_base().into());
                    apply_queued_trap(&mut self.state, QueuedTrap { target, csrs });
                    self.apply_fp_record(None, Some(csrs.mcause));
                } else {
                    self.apply_fp_record(None, None);
                }
                return Ok(());
            }
            cycle_count += 1;
            if cycle_count.is_multiple_of(1024)
                && let Some(err) = self.take_stop()
            {
                return Err(err);
            }
        }
        // The core retired an instruction: it is alive, so feed the watchdog. A core
        // that stops committing (deadlock, or an access that never completes) stops
        // feeding it, and the trip is what turns the stall into `Stalled`.
        if let Some(ref wd) = self.watchdog {
            wd.feed(self.cycle_count);
        }
        if let Some(ec) = self.pending_exit_code.take() {
            return Err(SimulatorInnerError::ProgramExit(ec));
        }
        if let Some(e) = self.pending_bus_error.take() {
            return Err(from_state_error(StateError::BusError(e)));
        }
        let msg = self.commit_buffer.remove(0);
        // Breakpoints are kept as 32-bit addresses for now; RV64 PCs above 4 GiB
        // cannot match one (see RV64-ABI.md, remu-side follow-ups).
        let next_pc32 = msg.next_pc.to_u32();
        if IS_DUT && self.breakpoints.contains(&next_pc32) {
            if !self.breakpoint_apply_next {
                self.breakpoint_apply_next = true;
                self.commit_buffer.insert(0, msg);
                return Err(SimulatorInnerError::BreakpointHit(next_pc32));
            }
            self.breakpoint_apply_next = false;
        }
        if TraceFlags::instruction(TRACE) && IS_DUT {
            let pc = *self.state.reg.pc;
            let inst = self.state.bus.read_32(pc.to_usize()).unwrap_or(0);
            self.tracer.borrow().disasm(pc.to_u64(), inst);
        }
        let trap = self.trap_csrs.take();
        let mret_mstatus = self.mret_mstatus.take();
        if RECORD && !P::ISA::HAS_F && msg.gpr_addr != 0 {
            self.last.gpr = Some((msg.gpr_addr, msg.gpr_data.to_u64()));
        }
        self.apply_commit(msg, trap, mret_mstatus);
        Ok(())
    }

    /// Push a commit from DPI; used by dpi_commit_trace.
    pub(crate) fn push_commit_impl(&mut self, msg: CommitMsg<<P::ISA as IsaDef>::XLEN>) {
        self.commit_buffer.push(msg);
    }

    /// Latch the device interrupt lines reported by the RTL.
    pub(crate) fn note_irq_lines(&mut self, bits: u32) {
        if bits != self.live_irq
            && let Some(log) = &mut self.events
        {
            log.observe(self.cycle_count, Input::Irq(bits));
        }
        self.live_irq = bits;
    }

    /// Latch the CSRs reported with a trap or `mret` commit.
    pub(crate) fn note_trap_state(&mut self, mepc: u32, mcause: u32, mstatus: u32, is_mret: bool) {
        if is_mret {
            self.mret_mstatus = Some(mstatus);
        } else {
            self.trap_csrs = Some(TrapCsrs {
                mepc,
                mcause,
                mstatus,
            });
        }
    }

    /// Poll the run's stop signal: the watchdog's trip outranks a plain interrupt, so
    /// a deadlock is reported as `Stalled` (the watchdog already printed the details)
    /// and Ctrl+C as `Interrupted`.
    fn take_stop(&self) -> Option<SimulatorInnerError> {
        if self.watchdog.as_ref().is_some_and(Watchdog::tripped) {
            // The trip printed its own diagnostic; nothing else to say here. Clear the
            // flag the watchdog raised so the harness does not report it as Ctrl+C.
            self.interrupt.store(false, Ordering::Relaxed);
            return Some(SimulatorInnerError::Stalled);
        }
        self.interrupt
            .swap(false, Ordering::Relaxed)
            .then_some(SimulatorInnerError::Interrupted)
    }

    /// Set by the DPI bus path when an access fails; consumed by step_once.
    pub(crate) fn set_pending_bus_error(&mut self, e: BusError) {
        self.pending_bus_error.get_or_insert_with(|| Box::new(e));
    }

    /// Set by dpi_write when sifive_test_finisher is written; consumed by step_once.
    pub(crate) fn set_pending_exit_code(&mut self, ec: ExitCode) {
        self.pending_exit_code = Some(ec);
    }

    /// Run one clock cycle (low + high phase). TRACE_CYCLE const selects whether to dump; trace_dump is DCE'd when false.
    fn cycle<const TRACE_CYCLE: u64>(&mut self) {
        self.cycle_count += 1;
        let dump = TraceFlags::waveform(TRACE_CYCLE)
            && IS_DUT
            && self
                .wave
                .as_ref()
                .is_none_or(|w| (w.first..=w.last).contains(&self.cycle_count));
        if dump
            && let Some(w) = &self.wave
            && self.cycle_count == w.first
        {
            let path = CString::new(w.path.as_os_str().as_encoded_bytes()).unwrap();
            unsafe {
                self.fns
                    .trace_open(self.sim_ptr, self.model_c.as_ptr(), path.as_ptr());
            }
        }
        let model_ptr = self.model_c.as_ptr();
        unsafe {
            if !P::ISA::HAS_F {
                self.fns.set_clock(self.sim_ptr, model_ptr, 0);
                self.fns.eval(self.sim_ptr, model_ptr);
            }
            if dump {
                self.fns.trace_dump(self.sim_ptr);
            }
            self.fns.set_clock(self.sim_ptr, model_ptr, 1);
            self.fns.eval(self.sim_ptr, model_ptr);
            if dump {
                self.fns.trace_dump(self.sim_ptr);
            }
            if P::ISA::HAS_F {
                self.fns.set_clock(self.sim_ptr, model_ptr, 0);
                self.fns.eval(self.sim_ptr, model_ptr);
            }
        }
        if let Some(log) = &mut self.events
            && log.replaying()
        {
            log.check(self.cycle_count);
            if log.captured.error.is_some() {
                self.interrupt.store(true, Ordering::Relaxed);
            }
        }
    }

    /// Path for waveform file (target/trace.fst when under cargo, else trace.fst in cwd or exe dir).
    fn trace_path() -> std::path::PathBuf {
        std::env::var_os("CARGO_TARGET_DIR")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::current_exe().ok().and_then(|p| {
                    let exe_dir = p.parent()?;
                    let target = exe_dir.parent()?;
                    if exe_dir
                        .file_name()
                        .map(|n| n == "debug" || n == "release")
                        .unwrap_or(false)
                    {
                        Some(target.to_path_buf())
                    } else {
                        Some(exe_dir.to_path_buf())
                    }
                })
            })
            .map(|d| d.join("trace.fst"))
            .unwrap_or_else(|| std::path::PathBuf::from("trace.fst"))
    }

    pub(crate) fn note_fp_trace(&mut self, pc: u32, inst: u32, meta: u32, data: u32) {
        let fp = (meta & 1 != 0).then_some(FpTrace {
            write: (meta & 2 != 0).then_some((((meta >> 3) & 31) as u8, data)),
            dirty: meta & 4 != 0,
        });
        self.fp_record = Some(FpRecord {
            last: Retirement {
                pc,
                inst,
                fp,
                ..Default::default()
            },
            fcsr: (meta >> 8) as u8,
            fs: (meta >> 16) & 3,
        });
    }

    fn apply_fp_record(&mut self, writeback: Option<(u8, u32)>, trap: Option<u32>) {
        let Some(FpRecord { mut last, fcsr, fs }) = self.fp_record.take() else {
            self.last = Retirement::default();
            return;
        };
        last.retired = writeback.is_some();
        last.gpr = writeback
            .filter(|(rd, _)| *rd != 0)
            .map(|(rd, data)| (rd, data.into()));
        last.trap = trap;
        let reg = &mut self.state.reg;
        reg.csr.mstatus = (reg.csr.mstatus & !0x6000) | (fs << 13);
        reg.csr.mstatus_refresh_sd();
        let bank = reg.fpr.bank_mut();
        self.last = last;
        if last.retired
            && let Some(trace) = last.fp
        {
            bank.fcsr = fcsr;
            if let Some((idx, data)) = trace.write {
                bank.raw_write(idx.into(), data);
            }
        }
    }

    /// Apply a commit to state (for difftest).
    fn apply_commit(
        &mut self,
        msg: CommitMsg<<P::ISA as IsaDef>::XLEN>,
        trap: Option<TrapCsrs>,
        mret_mstatus: Option<u32>,
    ) {
        self.last_commit_is_mmio = msg.is_mmio;
        self.queued_trap = apply_commit_to_state(&mut self.state, &msg, trap, mret_mstatus);
        if P::ISA::HAS_F {
            self.apply_fp_record(Some((msg.gpr_addr, msg.gpr_data.to_u32())), None);
        }
    }

    /// Read every `stat_*` signal the RTL exposes — assembled value plus actual
    /// width — and check it against the schema. A declared counter that the RTL
    /// does not expose, or exposes at a different width, is a build mismatch;
    /// an exposed signal the schema does not declare is ignored with a warning
    /// (the schema is the contract).
    fn sample_counters(&self, schema: &StatSchema) -> Result<StatCollector, String> {
        let mut collector = StatCollector::default();
        let n = unsafe {
            self.fns.iter_stats(
                self.sim_ptr,
                Some(collect_stat_cb),
                &mut collector as *mut _ as *mut std::ffi::c_void,
            )
        };
        if n < 0 {
            return Err("nzea_iter_stats failed: VPI unavailable (is --vpi enabled?)".to_string());
        }

        for c in &schema.counters {
            let Some(actual) = collector.width.get(&c.name) else {
                return Err(format!(
                    "schema declares counter `{}` (source `{}`) but the RTL exposes no such signal (build mismatch)",
                    c.name, c.source
                ));
            };
            if *actual != c.width {
                return Err(format!(
                    "schema declares counter `{}` (source `{}`) as {}-bit but the RTL exposes it as {}-bit (build mismatch)",
                    c.name, c.source, c.width, actual
                ));
            }
        }

        // The collector hands them out in hash order, so sort: warnings must not
        // reorder between runs.
        let mut undeclared: Vec<&str> = collector
            .raw
            .keys()
            .map(String::as_str)
            .filter(|n| schema.counter_index(n).is_none())
            .collect();
        undeclared.sort_unstable();
        for name in undeclared {
            eprintln!(
                "warning: nzea RTL exposes `{name}` but the schema does not declare it; ignoring"
            );
        }
        Ok(collector)
    }
}

impl<P, const IS_DUT: bool> Drop for SimulatorNzea<P, IS_DUT>
where
    P: SimulatorPolicy + 'static,
    P::ISA: NzeaIsa,
{
    fn drop(&mut self) {
        unsafe {
            self.fns.destroy(self.sim_ptr, self.model_c.as_ptr());
            clear_nzea::<P, IS_DUT>();
        }
    }
}

impl<P> SimulatorDut for SimulatorNzea<P, true>
where
    P: SimulatorPolicy + 'static,
    P::ISA: NzeaIsa,
{
    type Policy = P;

    fn set_breakpoint(&mut self, addr: u32) -> Result<(), SimulatorInnerError> {
        if addr % 4 != 0 {
            return Err(SimulatorInnerError::BreakpointError(
                BreakpointErrorKind::NotAligned,
            ));
        }
        if !self.breakpoints.contains(&addr) {
            self.breakpoints.push(addr);
        }
        Ok(())
    }

    fn del_breakpoint(&mut self, addr: u32) -> Result<(), SimulatorInnerError> {
        if let Some(pos) = self.breakpoints.iter().position(|&x| x == addr) {
            self.breakpoints.remove(pos);
            Ok(())
        } else {
            Err(SimulatorInnerError::BreakpointError(
                BreakpointErrorKind::NotFound(addr),
            ))
        }
    }

    fn print_breakpoints(&self) {
        self.tracer.borrow().breakpoint_print(&self.breakpoints);
    }

    /// Schema-backed statistics: the RTL declares counters, regions and derived
    /// expressions; remu reads them, evaluates them and renders them. Nothing
    /// here is hardcoded — the schema is the contract.
    fn platform_stats(&self, cmd: &StatCmd) -> Result<Vec<StatGroup>, String> {
        let schema = match &self.schema {
            Ok(Some(s)) => s,
            Ok(None) => {
                return Err(
                    "this build exposes no stats (no <Design>.stats.toml next to filelist.f)"
                        .to_string(),
                );
            }
            Err(e) => return Err(e.clone()),
        };
        let counters = self.sample_counters(schema)?;

        // Derived values: evaluated once, in file order (references only point
        // upwards, so a single pass resolves every entry).
        let values = schema.eval_derived(&counters.raw);
        let counter_entry = |i: usize| StatEntry::Counter {
            name: schema.counters[i].name.clone(),
            value: counters.raw[&schema.counters[i].name],
        };
        let derived_entry = |i: usize| StatEntry::Derived {
            name: schema.derived[i].name.clone(),
            value: values[i]
                .as_ref()
                .ok()
                .copied()
                .filter(|value| value.is_finite()),
            unit: schema.derived[i].unit.clone(),
            digits: schema.derived[i].digits,
            display: schema.derived[i].render(&values[i]),
        };

        // The schema owns selection, grouping and order (`plan`); remu renders
        // each group as one titled display block.
        let mut out = Vec::new();
        for p in schema.plan(cmd)? {
            let region = &schema.regions[p.region];
            let mut entries = Vec::new();
            for i in p.counters {
                entries.push(counter_entry(i));
            }
            for i in p.derived {
                entries.push(derived_entry(i));
            }
            out.push(StatGroup {
                name: region.name.clone(),
                doc: region.doc.clone(),
                entries,
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use remu_isa::isa::RV32IM;
    use remu_types::Tracer;

    use super::*;

    type P = remu_state::StateFastProfile<RV32IM>;

    struct NoTracer;

    impl Tracer for NoTracer {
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

    fn state() -> State<P> {
        let tracer: remu_types::TracerDyn = Rc::new(RefCell::new(NoTracer));
        State::new(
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
            true,
        )
    }

    fn commit(next_pc: u32) -> CommitMsg<u32> {
        CommitMsg {
            next_pc,
            csr_valid: false,
            csr_addr: 0,
            csr_data: 0,
            gpr_addr: 0,
            gpr_data: 0,
            is_mmio: false,
        }
    }

    #[test]
    fn trap_commit_lands_on_the_next_step() {
        let mut state = state();
        let csrs = TrapCsrs {
            mepc: 0x8000_0204,
            mcause: 0x8000_0007,
            mstatus: 0x1880,
        };
        let mut msg = commit(0x8000_0100);
        msg.gpr_addr = 5;
        msg.gpr_data = 0x42;

        let queued = apply_commit_to_state(&mut state, &msg, Some(csrs), None)
            .expect("trap queued for the next step");

        assert_eq!(state.reg.gpr.raw_read(5), 0x42, "instruction still retires");
        assert_eq!(*state.reg.pc, 0x8000_0204, "parked on the next PC");
        assert_eq!(state.reg.csr.mepc, 0, "trap CSRs wait a step");
        assert_eq!(queued.target, 0x8000_0100);

        apply_queued_trap(&mut state, queued);
        assert_eq!(*state.reg.pc, 0x8000_0100);
        assert_eq!(state.reg.csr.mepc, 0x8000_0204);
        assert_eq!(state.reg.csr.mcause, 0x8000_0007);
        assert_eq!(state.reg.csr.mstatus, 0x1880);
    }

    #[test]
    fn mret_commit_restores_mstatus_immediately() {
        let mut state = state();
        let msg = commit(0x8000_0200);

        let queued = apply_commit_to_state(&mut state, &msg, None, Some(0x1880));

        assert!(queued.is_none());
        assert_eq!(*state.reg.pc, 0x8000_0200);
        assert_eq!(state.reg.csr.mstatus, 0x1880);
    }

    #[test]
    fn normal_commit_sets_the_next_pc() {
        let mut state = state();
        let msg = commit(0x8000_0104);

        assert!(apply_commit_to_state(&mut state, &msg, None, None).is_none());
        assert_eq!(*state.reg.pc, 0x8000_0104);
    }
}
