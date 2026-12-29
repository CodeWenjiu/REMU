remu_macro::mod_pub!(crate, flow);
remu_macro::mod_prv!(
    simulator_trait,
    error,
    func,
    stat,
    platform_config,
    retirement
);
remu_macro::mod_pub!(prelude, replay);

pub use error::{
    BreakpointErrorKind, DifftestMismatchList, RefErrorKind, SimulatorError, SimulatorInnerError,
    from_state_error,
};
pub use flow::{BackendArgKv, CpuOption, SimulatorPolicy};
pub use func::{FuncCmd, TraceCmd};
pub use platform_config::PlatformConfig;
pub use retirement::{FpTrace, Retirement};
pub use simulator_trait::{SimulatorCore, SimulatorDut, SimulatorRef};
pub use stat::{StatArgs, StatCmd, StatEntry, StatGroup, StatOutput};

pub fn workspace_root() -> &'static std::path::Path {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|dir| dir.join("Cargo.lock").is_file())
        .expect("remu workspace Cargo.lock")
}
