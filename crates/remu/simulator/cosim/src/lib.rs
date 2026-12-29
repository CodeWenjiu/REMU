remu_macro::mod_prv!(
    dpi,
    ffi,
    flash,
    flow,
    runtime,
    simulator,
    stat_schema,
    supported_isa,
    target,
    watchdog,
);

// Public API
pub use flash::{CosimAction, flash};
pub use flow::validate_options;
pub use simulator::SimulatorCosim;
pub use supported_isa::CosimIsaKind;

// Internal cross-module access
pub(crate) use dpi::{CommitMsg, clear_cosim, set_cosim};
pub(crate) use ffi::{CosimIsa, assemble_stat_value};
pub(crate) use target::RtlTarget;
pub(crate) use watchdog::Watchdog;
