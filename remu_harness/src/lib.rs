remu_macro::mod_pub!(prelude);
remu_macro::mod_pub!(crate, flow);
remu_macro::mod_prv!(
    error,
    func,
    run_state,
    isa_dispatch,
    stat_json,
    machine,
    node,
    interrupt
);

pub use error::{ErrorStyle, HarnessError};
pub use flow::HarnessPolicy;
pub use interrupt::Interrupt;
pub use isa_dispatch::RemuIsaKind;
pub use node::{Node, NodeState, spawn as spawn_node};
pub use remu_simulator::{
    BackendArgKv, CpuOption, FuncCmd, PlatformConfig, SimulatorCore, SimulatorDut, SimulatorOption,
    SimulatorRef, StatArgs, StatCmd, StatOutput,
};
pub use remu_simulator_nzea::SimulatorNzea;
pub use remu_simulator_remu::SimulatorRemu;
pub use remu_simulator_spike::SimulatorSpike;
pub use remu_state::{Console, StateCmd};
pub use run_state::{HaltReason, RunOutcome, RunState};

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use remu_state::bus::SystemResources;
use remu_types::{ExitCode, TracerDyn};

use node::NodeCmd;

/// Identifies one simulated machine inside a [`Harness`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(pub usize);

impl std::fmt::Display for NodeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Builds one node's tracer inside that node's thread, from its node id and CPU option.
pub type TracerFactory = dyn Fn(NodeId, &CpuOption) -> TracerDyn + Send + Sync;

/// Creates a node thread with the backend chosen by its CPU option.
pub type NodeSpawner =
    dyn Fn(NodeId, CpuOption, Arc<TracerFactory>, Arc<AtomicBool>) -> Node + Send + Sync;

/// The harness drives one or more simulated machines, each on its own thread.
/// Selection is the debugger's session state, not the execution layer's: the
/// harness is addressed by node.
pub struct Harness {
    nodes: Vec<Node>,
    /// Keeps the system's lazy resource cells alive for every node.
    _system_resources: SystemResources,
}

impl Harness {
    pub fn new(
        opt: SimulatorOption,
        make_tracer: impl Fn(NodeId, &CpuOption) -> TracerDyn + Send + Sync + 'static,
        interrupt: Arc<Interrupt>,
        spawner: Arc<NodeSpawner>,
    ) -> Self {
        Self::with_cpus(opt.cpus, make_tracer, interrupt, spawner)
    }

    /// Build a harness from `cpus`, spawning one thread per processor.
    /// `make_tracer` runs inside each node's thread so every machine can own
    /// its output frontend.
    pub fn with_cpus(
        cpus: impl IntoIterator<Item = CpuOption>,
        make_tracer: impl Fn(NodeId, &CpuOption) -> TracerDyn + Send + Sync + 'static,
        interrupt: Arc<Interrupt>,
        spawner: Arc<NodeSpawner>,
    ) -> Self {
        let make_tracer: Arc<TracerFactory> = Arc::new(make_tracer);
        let mut cpus: Vec<CpuOption> = cpus.into_iter().collect();
        let system_resources = share_resources(&mut cpus);
        let nodes = cpus
            .into_iter()
            .enumerate()
            .map(|(index, cpu)| {
                let id = NodeId(index);
                spawner(id, cpu, Arc::clone(&make_tracer), interrupt.arm())
            })
            .collect();
        Self {
            nodes,
            _system_resources: system_resources,
        }
    }

    pub fn node_ids(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.nodes.iter().map(Node::id)
    }

    pub fn contains(&self, id: NodeId) -> bool {
        self.nodes.get(id.0).is_some_and(|node| node.id() == id)
    }

    /// Coarse lifecycle state of `id`, or `None` if there is no such node.
    pub fn node_state(&self, id: NodeId) -> Option<NodeState> {
        self.nodes.get(id.0).map(Node::state)
    }

    /// Start `id` without waiting for it to stop.
    pub fn start(&self, id: NodeId, max_steps: Option<usize>) -> Result<(), HarnessError> {
        self.node(id)?.start(max_steps)
    }

    /// Wait for the most recent [`Harness::start`] on `id` to finish.
    pub fn wait(&self, id: NodeId) -> Result<RunOutcome, HarnessError> {
        self.node(id)?.wait()
    }

    pub fn is_pending(&self, id: NodeId) -> bool {
        self.nodes.get(id.0).is_some_and(Node::is_pending)
    }

    pub fn try_wait(&self, id: NodeId) -> Option<Result<RunOutcome, HarnessError>> {
        self.nodes.get(id.0)?.try_wait()
    }

    pub fn trip_stop(&self, id: NodeId) -> Result<(), HarnessError> {
        self.node(id)?.trip_stop();
        Ok(())
    }

    pub fn trip_stop_all(&self) {
        for node in &self.nodes {
            node.trip_stop();
        }
    }

    /// Run `id` until it stops or exits.
    pub fn run(&self, id: NodeId, max_steps: Option<usize>) -> Result<RunOutcome, HarnessError> {
        let node = self.node(id)?;
        node.start(max_steps)?;
        node.wait()
    }

    /// Run every node in `ids` concurrently and wait for all of them.
    pub fn run_all(
        &self,
        ids: impl IntoIterator<Item = NodeId>,
        max_steps: Option<usize>,
    ) -> Result<RunOutcome, HarnessError> {
        let ids: Vec<NodeId> = ids.into_iter().collect();
        for &id in &ids {
            self.start(id, max_steps)?;
        }
        let mut outcome = RunOutcome::Done;
        for id in ids {
            outcome = merge_system_outcomes(outcome, self.wait(id)?);
        }
        Ok(outcome)
    }

    /// Ask every node to stop, then wait for any outstanding run to land.
    pub fn stop(&self) -> Result<RunOutcome, HarnessError> {
        for node in &self.nodes {
            node.trip_stop();
        }
        let mut outcome = RunOutcome::Done;
        for node in &self.nodes {
            outcome = merge_system_outcomes(outcome, node.wait_if_pending()?);
        }
        Ok(outcome)
    }

    pub fn func(&self, id: NodeId, subcmd: FuncCmd) -> Result<(), HarnessError> {
        self.node(id)?.exec(NodeCmd::Func(subcmd))
    }

    pub fn state(&self, id: NodeId, subcmd: StateCmd) -> Result<(), HarnessError> {
        self.node(id)?.exec(NodeCmd::State(subcmd))
    }

    pub fn ref_state(&self, id: NodeId, subcmd: StateCmd) -> Result<(), HarnessError> {
        self.node(id)?.exec(NodeCmd::RefState(subcmd))
    }

    pub fn set_breakpoint(&self, id: NodeId, addr: u32) -> Result<(), HarnessError> {
        self.node(id)?.exec(NodeCmd::SetBreakpoint(addr))
    }

    pub fn del_breakpoint(&self, id: NodeId, addr: u32) -> Result<(), HarnessError> {
        self.node(id)?.exec(NodeCmd::DelBreakpoint(addr))
    }

    pub fn print_breakpoints(&self, id: NodeId) -> Result<(), HarnessError> {
        self.node(id)?.exec(NodeCmd::PrintBreakpoints)
    }

    pub fn stat(&self, id: NodeId, args: StatArgs) -> Result<(), HarnessError> {
        self.node(id)?.exec(NodeCmd::Stat(args))
    }

    /// Install a per-node console sink (the system layer owns the destination).
    pub fn set_console(
        &self,
        mut make: impl FnMut(NodeId) -> Arc<dyn Console>,
    ) -> Result<(), HarnessError> {
        for id in self.node_ids() {
            self.node(id)?.exec(NodeCmd::SetConsole(make(id)))?;
        }
        Ok(())
    }

    fn node(&self, id: NodeId) -> Result<&Node, HarnessError> {
        self.nodes.get(id.0).ok_or(HarnessError::UnknownNode(id))
    }
}

/// Create one lazy resource set for the whole system and inject the same cells
/// into every node, so shared resources resolve to one instance across nodes.
fn share_resources(cpus: &mut [CpuOption]) -> SystemResources {
    let system = SystemResources::default();
    for cpu in cpus {
        cpu.state.bus.system_resources = system.clone();
    }
    system
}

/// Aggregate per-node outcomes: a failing exit wins over a good one, an exit
/// wins over a halt, and the first halt is kept.
fn merge_system_outcomes(first: RunOutcome, second: RunOutcome) -> RunOutcome {
    use RunOutcome::{Done, ProgramExit, Stopped};

    match (first, second) {
        (ProgramExit(ExitCode::Bad), _) | (_, ProgramExit(ExitCode::Bad)) => {
            ProgramExit(ExitCode::Bad)
        }
        (ProgramExit(code), _) | (_, ProgramExit(code)) => ProgramExit(code),
        (Stopped(reason), _) | (_, Stopped(reason)) => Stopped(reason),
        (Done, Done) => Done,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::ops::Range;
    use std::rc::Rc;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicBool;

    use remu_isa::AllUsize;
    use remu_isa::isa::RV32IM;
    use remu_isa::isa::reg::Gpr;
    use remu_state::StateFastProfile;
    use remu_state::bus::{BusCmd, DeviceConfig, DeviceKind, WriteCommand};
    use remu_types::{DynDiagError, ExitCode, Tracer, TracerDyn};

    use super::*;

    struct NoTracer;

    impl Tracer for NoTracer {
        fn print(&self, _message: &str) {}
        fn mem_print(
            &self,
            _begin: usize,
            _data: &[u8],
            _result: Result<(), Box<dyn DynDiagError>>,
        ) {
        }
        fn mem_show(&self, _begin: usize, _data: Result<AllUsize, Box<dyn DynDiagError>>) {}
        fn mem_show_map(&self, _map: Vec<(String, Range<usize>)>) {}
        fn reg_print(&self, _regs: &[(Gpr, AllUsize); 32], _range: Range<usize>) {}
        fn reg_show(&self, _index: Gpr, _data: AllUsize) {}
        fn disasm(&self, _pc: u64, _inst: u32) {}
    }

    struct Collect {
        buf: Arc<Mutex<Vec<u8>>>,
    }

    impl Console for Collect {
        fn write(&self, bytes: &[u8]) -> std::io::Result<()> {
            self.buf.lock().unwrap().extend_from_slice(bytes);
            Ok(())
        }
    }

    struct TestConfig;

    impl PlatformConfig for TestConfig {
        type Policy = StateFastProfile<RV32IM>;
        type Dut = SimulatorRemu<Self::Policy, true>;
        type Ref = ();

        fn create_dut(opt: &CpuOption, tracer: TracerDyn, interrupt: Arc<AtomicBool>) -> Self::Dut {
            let mut dut =
                <Self::Dut as SimulatorCore<Self::Policy>>::new(opt.clone(), tracer, interrupt);
            <Self::Dut as SimulatorCore<Self::Policy>>::init(&mut dut);
            dut
        }

        fn create_ref(_: &CpuOption, _: TracerDyn, _: Arc<AtomicBool>) -> Self::Ref {}
    }

    fn cpu_option() -> CpuOption {
        CpuOption {
            isa: "riscv32im".parse().expect("test ISA"),
            ..Default::default()
        }
    }

    fn write_word_cmd(addr: usize, value: u32) -> StateCmd {
        StateCmd::Bus {
            subcmd: BusCmd::Write {
                subcmd: WriteCommand::U32 { addr, value },
            },
        }
    }

    /// `lui t0, 0x10000; addi t1, x0, byte; sb t1, 0(t0); jal x0, 0`
    fn uart_program(byte: u8) -> [u32; 4] {
        [
            (0x10000 << 12) | (5 << 7) | 0x37,
            ((byte as u32) << 20) | (6 << 7) | 0x13,
            (6 << 20) | (5 << 15) | 0x23,
            0x0000_006f,
        ]
    }

    /// `lui t0, 0x100; li t1, value; sw t1, 0(t0)`: write to the finisher.
    fn exit_program(value: u32) -> [u32; 4] {
        let hi = value >> 12;
        let lo = value & 0xfff;
        [
            (0x100 << 12) | (5 << 7) | 0x37,
            (hi << 12) | (6 << 7) | 0x37,
            (lo << 20) | (6 << 15) | (6 << 7) | 0x13,
            (6 << 20) | (5 << 15) | (2 << 12) | 0x23,
        ]
    }

    const MAILBOX_BASE: usize = 0x1000_2000;

    /// `lui t0, 0x10002; addi t1, x0, byte; sw t1, 4(t0); jal x0, 0`
    fn mailbox_sender(byte: u32) -> [u32; 4] {
        [
            (0x10002 << 12) | (5 << 7) | 0x37,
            (byte << 20) | (6 << 7) | 0x13,
            (6 << 20) | (5 << 15) | (2 << 12) | (4 << 7) | 0x23,
            0x0000_006f,
        ]
    }

    /// `lui t0, 0x10002; lui t1, 0x10000; lui t4, 0x100; lw t3, 8(t0);
    ///  sb t3, 0(t1); lui t5, 5; addi t5, t5, 0x555; sw t5, 0(t4)`
    ///
    /// Reads one word from the mailbox, prints its low byte on the UART, then
    /// exits successfully through the finisher.
    fn mailbox_receiver() -> [u32; 8] {
        [
            (0x10002 << 12) | (5 << 7) | 0x37,
            (0x10000 << 12) | (6 << 7) | 0x37,
            (0x100 << 12) | (29 << 7) | 0x37,
            (8 << 20) | (5 << 15) | (2 << 12) | (28 << 7) | 0x03,
            (28 << 20) | (6 << 15) | 0x23,
            (5 << 12) | (30 << 7) | 0x37,
            (0x555 << 20) | (30 << 15) | (30 << 7) | 0x13,
            (30 << 20) | (29 << 15) | (2 << 12) | 0x23,
        ]
    }

    fn load_program(harness: &Harness, id: NodeId, program: impl IntoIterator<Item = u32>) {
        for (index, word) in program.into_iter().enumerate() {
            harness
                .state(id, write_word_cmd(0x8000_0000 + 4 * index, word))
                .unwrap();
        }
    }

    type Sinks = Vec<Arc<Mutex<Vec<u8>>>>;

    fn two_node_harness_with(options: [CpuOption; 2]) -> (Harness, Sinks) {
        let harness = Harness::with_cpus(
            options,
            |_id, _cpu| -> TracerDyn { Rc::new(RefCell::new(NoTracer)) },
            Interrupt::new(),
            Arc::new(|id, opt, tracer, stop| spawn_node::<TestConfig>(id, opt, tracer, stop)),
        );
        let sinks: Vec<Arc<Mutex<Vec<u8>>>> =
            (0..2).map(|_| Arc::new(Mutex::new(Vec::new()))).collect();
        let sinks_for_console = sinks.clone();
        harness
            .set_console(move |id| -> Arc<dyn Console> {
                Arc::new(Collect {
                    buf: Arc::clone(&sinks_for_console[id.0]),
                })
            })
            .unwrap();
        (harness, sinks)
    }

    fn two_node_harness() -> (Harness, Sinks) {
        two_node_harness_with([cpu_option(), cpu_option()])
    }

    #[test]
    fn run_all_steps_every_node() {
        let (harness, sinks) = two_node_harness();
        for (id, byte) in [(NodeId(0), b'0'), (NodeId(1), b'1')] {
            load_program(&harness, id, uart_program(byte));
        }

        let ids: Vec<NodeId> = harness.node_ids().collect();
        let outcome = harness.run_all(ids, Some(4)).unwrap();

        assert_eq!(outcome, RunOutcome::Stopped(HaltReason::StepLimit));
        assert_eq!(&*sinks[0].lock().unwrap(), b"0");
        assert_eq!(&*sinks[1].lock().unwrap(), b"1");
        for id in harness.node_ids() {
            assert_eq!(harness.node_state(id), Some(NodeState::Halted));
        }
    }

    #[test]
    fn mailbox_carries_a_word_between_nodes() {
        let mut options = [cpu_option(), cpu_option()];
        for opt in &mut options {
            opt.state.bus.devices = vec![DeviceConfig {
                kind: DeviceKind::Mailbox,
                start: MAILBOX_BASE,
            }];
        }
        let (harness, sinks) = two_node_harness_with(options);

        load_program(&harness, NodeId(0), mailbox_sender(b'A' as u32));
        load_program(&harness, NodeId(1), mailbox_receiver());

        // Send first so the receiver finds the word already queued.
        assert_eq!(
            harness.run(NodeId(0), Some(4)).unwrap(),
            RunOutcome::Stopped(HaltReason::StepLimit)
        );
        assert_eq!(
            harness.run(NodeId(1), None).unwrap(),
            RunOutcome::ProgramExit(ExitCode::Good)
        );
        assert!(sinks[0].lock().unwrap().is_empty());
        assert_eq!(&*sinks[1].lock().unwrap(), b"A");
    }

    #[test]
    fn run_all_prefers_a_bad_exit() {
        let (harness, _sinks) = two_node_harness();
        load_program(&harness, NodeId(0), exit_program(0x5555));
        load_program(&harness, NodeId(1), exit_program(0x3333));

        let ids: Vec<NodeId> = harness.node_ids().collect();
        let outcome = harness.run_all(ids, None).unwrap();

        assert_eq!(outcome, RunOutcome::ProgramExit(ExitCode::Bad));
    }

    #[test]
    fn stop_halts_every_running_node() {
        let (harness, _sinks) = two_node_harness();
        // `jal x0, 0`: spin forever so only a stop can end the run.
        for id in [NodeId(0), NodeId(1)] {
            harness
                .state(id, write_word_cmd(0x8000_0000, 0x0000_006f))
                .unwrap();
        }

        harness.start(NodeId(0), None).unwrap();
        harness.start(NodeId(1), None).unwrap();

        assert_eq!(
            harness.stop().unwrap(),
            RunOutcome::Stopped(HaltReason::User)
        );
    }
}
