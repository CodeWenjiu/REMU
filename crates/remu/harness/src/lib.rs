remu_macro::mod_pub!(prelude);
remu_macro::mod_pub!(crate, flow);
remu_macro::mod_prv!(
    error,
    func,
    run_state,
    isa_dispatch,
    stat_json,
    harness,
    monitor
);

pub use error::{ErrorStyle, HarnessError};
pub use flow::{HarnessPolicy, MonitorOptions};
pub use harness::Harness;
pub use isa_dispatch::RemuIsaKind;
pub use monitor::{Commit, RunSnapshot};
pub use remu_simulator::{
    BackendArgKv, CpuOption, FuncCmd, PlatformConfig, SimulatorCore, SimulatorDut, SimulatorRef,
    StatArgs, StatCmd, StatOutput, replay,
};
pub use remu_simulator_cosim::SimulatorCosim;
pub use remu_simulator_remu::SimulatorRemu;
pub use remu_simulator_spike::SimulatorSpike;
pub use remu_state::{Console, StateCmd};
pub use run_state::{HaltReason, RunOutcome, RunState};
