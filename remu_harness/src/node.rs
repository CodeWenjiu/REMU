//! A node's thread and its command surface.
//!
//! The [`Machine`] lives inside the thread; [`Node`] is the handle the harness
//! and debugger use. Commands and replies travel over channels, while a coarse
//! state mirror and the stop flag are atomics so the frontend can observe and
//! interrupt a running node without queueing behind the run.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

use remu_simulator::{FuncCmd, StatArgs};
use remu_state::{Console, StateCmd};

use crate::error::HarnessError;
use crate::machine::Machine;
use crate::run_state::{RunOutcome, RunState};
use crate::{CpuOption, NodeId, PlatformConfig, TracerFactory};

/// Coarse lifecycle state of a node, mirrored from its thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeState {
    Idle,
    Running,
    Halted,
    Exited,
}

impl NodeState {
    #[inline(always)]
    fn as_u8(self) -> u8 {
        match self {
            NodeState::Idle => 0,
            NodeState::Running => 1,
            NodeState::Halted => 2,
            NodeState::Exited => 3,
        }
    }

    #[inline(always)]
    fn from_u8(value: u8) -> Self {
        match value {
            1 => NodeState::Running,
            2 => NodeState::Halted,
            3 => NodeState::Exited,
            _ => NodeState::Idle,
        }
    }
}

impl From<RunState> for NodeState {
    fn from(state: RunState) -> Self {
        match state {
            RunState::Idle => NodeState::Idle,
            RunState::Running => NodeState::Running,
            RunState::Halted(_) => NodeState::Halted,
            RunState::Exited(_) => NodeState::Exited,
        }
    }
}

pub(crate) enum NodeCmd {
    Run(Option<usize>),
    Func(FuncCmd),
    State(StateCmd),
    RefState(StateCmd),
    SetBreakpoint(u32),
    DelBreakpoint(u32),
    PrintBreakpoints,
    Stat(StatArgs),
    SetConsole(Arc<dyn Console>),
    Shutdown,
}

pub(crate) enum NodeEvent {
    Ran(Result<RunOutcome, HarnessError>),
    Replied(Result<(), HarnessError>),
}

pub struct Node {
    id: NodeId,
    cmd_tx: Sender<NodeCmd>,
    evt_rx: Receiver<NodeEvent>,
    state: Arc<AtomicU8>,
    stop: Arc<AtomicBool>,
    /// A `Run` was started and its outcome has not been collected yet.
    pending: AtomicBool,
    join: Option<JoinHandle<()>>,
}

pub fn spawn<C: PlatformConfig>(
    id: NodeId,
    option: CpuOption,
    make_tracer: Arc<TracerFactory>,
    stop: Arc<AtomicBool>,
) -> Node {
    // The default 2 MiB thread stack cannot hold a full SoC construction
    // (bus + DUT + ref); the main thread's 8 MiB was the old floor.
    const STACK_SIZE: usize = 32 * 1024 * 1024;

    let (cmd_tx, cmd_rx) = mpsc::channel();
    let (evt_tx, evt_rx) = mpsc::channel();
    let state = Arc::new(AtomicU8::new(NodeState::Idle.as_u8()));
    let state_thread = Arc::clone(&state);
    let stop_thread = Arc::clone(&stop);
    let join = thread::Builder::new()
        .name(format!("remu-node-{id}"))
        .stack_size(STACK_SIZE)
        .spawn(move || {
            let tracer = make_tracer(id, &option);
            let mut machine = Machine::<C>::new(option, tracer, stop_thread);
            while let Ok(cmd) = cmd_rx.recv() {
                let event = match cmd {
                    NodeCmd::Run(max_steps) => {
                        state_thread.store(NodeState::Running.as_u8(), Ordering::Release);
                        let result = machine.run_steps(max_steps);
                        state_thread
                            .store(NodeState::from(machine.run_state()).as_u8(), Ordering::Release);
                        NodeEvent::Ran(result)
                    }
                    NodeCmd::Func(subcmd) => {
                        machine.func_exec(&subcmd);
                        NodeEvent::Replied(Ok(()))
                    }
                    NodeCmd::State(subcmd) => NodeEvent::Replied(machine.state_exec(&subcmd)),
                    NodeCmd::RefState(subcmd) => {
                        NodeEvent::Replied(machine.ref_state_exec(&subcmd))
                    }
                    NodeCmd::SetBreakpoint(addr) => {
                        NodeEvent::Replied(machine.set_breakpoint(addr))
                    }
                    NodeCmd::DelBreakpoint(addr) => {
                        NodeEvent::Replied(machine.del_breakpoint(addr))
                    }
                    NodeCmd::PrintBreakpoints => {
                        machine.print_breakpoints();
                        NodeEvent::Replied(Ok(()))
                    }
                    NodeCmd::Stat(args) => NodeEvent::Replied(machine.stat_exec(&args)),
                    NodeCmd::SetConsole(console) => {
                        machine.set_console(console);
                        NodeEvent::Replied(Ok(()))
                    }
                    NodeCmd::Shutdown => break,
                };
                if evt_tx.send(event).is_err() {
                    break;
                }
            }
        })
        .expect("failed to spawn a node thread");
    Node {
        id,
        cmd_tx,
        evt_rx,
        state,
        stop,
        pending: AtomicBool::new(false),
        join: Some(join),
    }
}

impl Node {
    #[inline(always)]
    pub(crate) fn id(&self) -> NodeId {
        self.id
    }

    #[inline(always)]
    pub(crate) fn state(&self) -> NodeState {
        NodeState::from_u8(self.state.load(Ordering::Acquire))
    }

    pub(crate) fn start(&self, max_steps: Option<usize>) -> Result<(), HarnessError> {
        // A stop only applies to a run that is already under way; drop any
        // stale request from the idle period before queueing the new run.
        self.stop.store(false, Ordering::SeqCst);
        self.pending.store(true, Ordering::SeqCst);
        if let Err(e) = self.send(NodeCmd::Run(max_steps)) {
            self.pending.store(false, Ordering::SeqCst);
            return Err(e);
        }
        Ok(())
    }

    pub(crate) fn wait(&self) -> Result<RunOutcome, HarnessError> {
        self.pending.store(false, Ordering::SeqCst);
        self.wait_event()
    }

    pub(crate) fn is_pending(&self) -> bool {
        self.pending.load(Ordering::Acquire)
    }

    pub(crate) fn try_wait(&self) -> Option<Result<RunOutcome, HarnessError>> {
        if !self.pending.load(Ordering::Acquire) {
            return None;
        }
        match self.evt_rx.try_recv() {
            Ok(NodeEvent::Ran(result)) => {
                self.pending.store(false, Ordering::SeqCst);
                Some(result)
            }
            Ok(NodeEvent::Replied(result)) => {
                self.pending.store(false, Ordering::SeqCst);
                Some(result.map(|()| RunOutcome::Done))
            }
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.pending.store(false, Ordering::SeqCst);
                Some(Err(HarnessError::NodeGone(self.id)))
            }
        }
    }

    /// Wait for an outstanding [`Node::start`], if any.
    pub(crate) fn wait_if_pending(&self) -> Result<RunOutcome, HarnessError> {
        if self.pending.swap(false, Ordering::SeqCst) {
            self.wait_event()
        } else {
            Ok(RunOutcome::Done)
        }
    }

    fn wait_event(&self) -> Result<RunOutcome, HarnessError> {
        match self.evt_rx.recv() {
            Ok(NodeEvent::Ran(result)) => result,
            Ok(NodeEvent::Replied(result)) => result.map(|()| RunOutcome::Done),
            Err(_) => Err(HarnessError::NodeGone(self.id)),
        }
    }

    pub(crate) fn exec(&self, cmd: NodeCmd) -> Result<(), HarnessError> {
        self.send(cmd)?;
        self.wait().map(|_| ())
    }

    #[inline(always)]
    pub(crate) fn trip_stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    fn send(&self, cmd: NodeCmd) -> Result<(), HarnessError> {
        self.cmd_tx
            .send(cmd)
            .map_err(|_| HarnessError::NodeGone(self.id))
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        self.trip_stop();
        let _ = self.cmd_tx.send(NodeCmd::Shutdown);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}
