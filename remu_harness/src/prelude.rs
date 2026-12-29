//! Public API surface of `remu_harness`. Import via `use remu_harness::prelude::*;`.
//!
//! Facade crate: re-exports preludes from simulator / state / types,
//! plus concrete simulator types and harness's own API.

pub use remu_simulator::CpuOption;
pub use remu_simulator::PlatformConfig;
pub use remu_simulator::SimulatorCore;

pub use remu_simulator::prelude::*;
pub use remu_simulator_cosim::SimulatorCosim;
pub use remu_simulator_remu::SimulatorRemu;
pub use remu_simulator_spike::SimulatorSpike;
pub use remu_state::prelude::*;
pub use remu_types::prelude::*;

pub use crate::{
    ErrorStyle, HaltReason, Harness, HarnessError, HarnessPolicy, RemuIsaKind, RunOutcome, RunState,
};
