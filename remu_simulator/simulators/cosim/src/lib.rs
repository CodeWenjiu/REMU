remu_macro::mod_prv!(
    dpi,
    ffi,
    flash,
    runtime,
    simulator_trait,
    stat_schema,
    supported_isa,
    target,
    watchdog,
);

// Public API
pub use flash::{CosimAction, flash};
pub use runtime::validate_options;
pub use simulator_trait::SimulatorCosim;
pub use supported_isa::CosimIsaKind;

// Internal cross-module access
pub(crate) use dpi::{CommitMsg, clear_cosim, set_cosim};
pub(crate) use ffi::{CosimApi, CosimIsa, assemble_stat_value};
pub(crate) use runtime::{CosimBuild, ensure_cosim_loaded, get_cosim_fns, verilog_dir};
pub(crate) use target::RtlTarget;
pub(crate) use watchdog::Watchdog;
