remu_macro::mod_pub!(prelude);
remu_macro::mod_pub!(crate, flow);
remu_macro::mod_prv!(error, func, run_state, isa_dispatch, stat_json, harness);

pub use error::{ErrorStyle, HarnessError};
pub use flow::HarnessPolicy;
pub use harness::Harness;
pub use isa_dispatch::RemuIsaKind;
pub use remu_simulator::{
    BackendArgKv, CpuOption, FuncCmd, PlatformConfig, SimulatorCore, SimulatorDut, SimulatorRef,
    StatArgs, StatCmd, StatOutput,
};
pub use remu_simulator_nzea::SimulatorNzea;
pub use remu_simulator_remu::SimulatorRemu;
pub use remu_simulator_spike::SimulatorSpike;
pub use remu_state::{Console, StateCmd};
pub use run_state::{HaltReason, RunOutcome, RunState};
