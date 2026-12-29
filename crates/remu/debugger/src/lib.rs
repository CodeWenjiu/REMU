use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::{self, JoinHandle};

use remu_harness::{Harness, HarnessError, MonitorOptions};
use remu_types::TracerDyn;

remu_macro::mod_pub!(prelude);
remu_macro::mod_pub!(crate, flow);
remu_macro::mod_prv!(boot, error, compound_command, run, artifact);

pub use artifact::Recording;

pub use compound_command::{CommandExpr, Op, ParseError, parse_expression, startup_to_expr};
pub use error::DebuggerError;
pub use flow::command::{BreakpointCmd, Command};
pub use flow::option::{DebuggerOption, RunOptions};
pub use remu_harness::{
    BackendArgKv, Console, CpuOption, ErrorStyle, HaltReason, PlatformConfig, RemuIsaKind,
    RunOutcome, RunSnapshot, RunState, SimulatorCore, SimulatorCosim, SimulatorDut, SimulatorRef,
    SimulatorRemu, SimulatorSpike, StatArgs, StatOutput,
};
pub use run::{start_all, stop_all, wait_all};

enum Request {
    Configure(MonitorOptions),
    Snapshot(Sender<Option<RunSnapshot>>),
    Run(Option<usize>),
    Execute(Command),
    Shutdown,
}

type Reply = (RunState, Result<RunOutcome, HarnessError>);

pub struct Debugger {
    requests: Sender<Request>,
    replies: Receiver<Reply>,
    stop: Arc<AtomicBool>,
    state: RunState,
    worker: Option<JoinHandle<()>>,
}

impl Debugger {
    pub fn new<C: PlatformConfig>(
        cpu: CpuOption,
        make_tracer: impl FnOnce() -> TracerDyn + Send + 'static,
        console: Arc<dyn Console>,
        stop: Arc<AtomicBool>,
    ) -> Result<Self, DebuggerError> {
        let (requests, rx) = mpsc::channel();
        let (tx, replies) = mpsc::channel();
        let interrupt = Arc::clone(&stop);
        let worker = thread::Builder::new()
            .name("remu-cpu".into())
            // Constructing a DUT and reference exceeds the default thread stack.
            .stack_size(32 * 1024 * 1024)
            .spawn(move || {
                let mut harness = match Harness::<C>::new(cpu, make_tracer(), interrupt) {
                    Ok(harness) => harness,
                    Err(error) => {
                        let _ = tx.send((RunState::Idle, Err(error)));
                        return;
                    }
                };
                harness.set_console(console);
                if tx.send((RunState::Idle, Ok(RunOutcome::Done))).is_err() {
                    return;
                }
                while let Ok(request) = rx.recv() {
                    let result = match request {
                        Request::Configure(options) => {
                            harness.configure_run(options).map(|()| RunOutcome::Done)
                        }
                        Request::Snapshot(reply) => {
                            let _ = reply.send(harness.run_snapshot());
                            continue;
                        }
                        Request::Run(limit) => harness.run_steps(limit),
                        Request::Execute(cmd) => {
                            cmd.execute(&mut harness).map(|()| RunOutcome::Done)
                        }
                        Request::Shutdown => break,
                    };
                    if tx.send((harness.run_state(), result)).is_err() {
                        break;
                    }
                }
            })?;
        let mut debugger = Self {
            requests,
            replies,
            stop,
            state: RunState::Idle,
            worker: Some(worker),
        };
        debugger.receive()?;
        Ok(debugger)
    }

    fn configure_run(&mut self, options: MonitorOptions) -> Result<(), DebuggerError> {
        self.ensure_idle()?;
        self.requests
            .send(Request::Configure(options))
            .map_err(|_| DebuggerError::Disconnected)?;
        self.receive().map(|_| ())
    }

    pub fn run_snapshot(&self) -> Result<Option<RunSnapshot>, DebuggerError> {
        self.ensure_idle()?;
        let (tx, rx) = mpsc::channel();
        self.requests
            .send(Request::Snapshot(tx))
            .map_err(|_| DebuggerError::Disconnected)?;
        rx.recv().map_err(|_| DebuggerError::Disconnected)
    }

    pub fn state(&self) -> RunState {
        self.state
    }

    /// A run stays pending until its reply has been collected, even if the CPU has halted.
    pub fn is_running(&self) -> bool {
        self.state == RunState::Running
    }

    pub fn start(&mut self, max_steps: Option<usize>) -> Result<(), DebuggerError> {
        self.ensure_idle()?;
        self.stop.store(false, Ordering::SeqCst);
        self.requests
            .send(Request::Run(max_steps))
            .map_err(|_| DebuggerError::Disconnected)?;
        self.state = RunState::Running;
        Ok(())
    }

    pub fn run(&mut self, max_steps: Option<usize>) -> Result<RunOutcome, DebuggerError> {
        self.start(max_steps)?;
        self.wait()
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    pub fn wait(&mut self) -> Result<RunOutcome, DebuggerError> {
        if !self.is_running() {
            return Ok(RunOutcome::Done);
        }
        self.receive()
    }

    pub fn try_wait(&mut self) -> Option<Result<RunOutcome, DebuggerError>> {
        if !self.is_running() {
            return None;
        }
        match self.replies.try_recv() {
            Ok(reply) => Some(self.finish(reply)),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(self.disconnected())),
        }
    }

    pub fn execute(&mut self, command: Command) -> Result<(), DebuggerError> {
        self.ensure_idle()?;
        self.requests
            .send(Request::Execute(command))
            .map_err(|_| DebuggerError::Disconnected)?;
        self.receive().map(|_| ())
    }

    fn ensure_idle(&self) -> Result<(), DebuggerError> {
        if self.is_running() {
            return Err(DebuggerError::Running);
        }
        Ok(())
    }

    fn receive(&mut self) -> Result<RunOutcome, DebuggerError> {
        match self.replies.recv() {
            Ok(reply) => self.finish(reply),
            Err(_) => Err(self.disconnected()),
        }
    }

    fn finish(&mut self, (state, result): Reply) -> Result<RunOutcome, DebuggerError> {
        self.state = state;
        result.map_err(DebuggerError::CommandExec)
    }

    fn disconnected(&mut self) -> DebuggerError {
        self.state = RunState::Halted(HaltReason::Error);
        DebuggerError::Disconnected
    }
}

impl Drop for Debugger {
    fn drop(&mut self) {
        self.stop();
        let _ = self.requests.send(Request::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Command {
    fn execute<C: PlatformConfig>(self, harness: &mut Harness<C>) -> Result<(), HarnessError> {
        match self {
            Self::Func { subcmd } => harness.func_exec(&subcmd),
            Self::State { subcmd } => harness.state_exec(&subcmd)?,
            Self::RefState { subcmd } => harness.ref_state_exec(&subcmd)?,
            Self::Breakpoint { subcmd } => match subcmd {
                BreakpointCmd::Set { addr } => harness.set_breakpoint(addr)?,
                BreakpointCmd::Del { addr } => harness.del_breakpoint(addr)?,
                BreakpointCmd::Print => harness.print_breakpoints(),
            },
            Self::Stat(args) => harness.stat_exec(&args)?,
        }
        Ok(())
    }
}
