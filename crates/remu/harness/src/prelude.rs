//! Public API surface of `remu_harness`. Import via `use remu_harness::prelude::*;`.
//!
//! Facade crate: re-exports preludes from simulator / state / types,
//! plus concrete simulator types and harness's own API.

pub use remu_simulator::{
    BreakpointErrorKind, CpuOption, DifftestMismatchList, FuncCmd, PlatformConfig, RefErrorKind,
    SimulatorCore, SimulatorDut, SimulatorError, SimulatorInnerError, SimulatorPolicy,
    SimulatorRef, StatCmd, StatEntry, StatGroup, TraceCmd, from_state_error,
};
pub use remu_simulator_cosim::SimulatorCosim;
pub use remu_simulator_remu::SimulatorRemu;
pub use remu_simulator_spike::SimulatorSpike;
pub use remu_state::prelude::{
    ObserverEvent, StateCmd, StateError, StateFastProfile, StateMmioProfile, StatePolicy,
};
pub use remu_types::prelude::{
    AllUsize, DifftestGroup, DifftestMismatchItem, DifftestRef, DifftestRegGroup, ExitCode,
    Platform, TraceFlags, TraceKind, TracerDyn, Xlen,
};

pub use crate::{
    ErrorStyle, HaltReason, Harness, HarnessError, HarnessPolicy, RemuIsaKind, RunOutcome, RunState,
};
