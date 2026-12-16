remu_macro::mod_prv!(
    dpi,
    flash,
    nzea_ffi,
    nzea_target,
    runtime,
    simulator_trait,
    stat_schema,
    supported_isa,
    watchdog,
);

// Public API
pub use flash::{NzeaAction, flash};
pub use runtime::validate_options;
pub use simulator_trait::SimulatorNzea;
pub use supported_isa::NzeaIsaKind;

// Internal cross-module access
pub(crate) use dpi::{CommitMsg, clear_nzea, set_nzea};
pub(crate) use nzea_ffi::{NzeaApi, NzeaIsa, assemble_stat_value};
pub(crate) use nzea_target::NzeaTarget;
pub(crate) use runtime::{NzeaBuild, ensure_nzea_loaded, get_nzea_fns, verilog_dir};
pub(crate) use watchdog::Watchdog;
