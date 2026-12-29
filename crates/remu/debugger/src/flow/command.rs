use remu_fmt::parse_prefixed_uint;
use remu_harness::{FuncCmd, StatArgs, StateCmd};

#[derive(Debug, clap::Subcommand)]
pub enum Command {
    /// Func Command
    Func {
        #[command(subcommand)]
        subcmd: FuncCmd,
    },

    /// State Command (DUT / remu)
    State {
        #[command(subcommand)]
        subcmd: StateCmd,
    },

    /// Reference model state
    RefState {
        #[command(subcommand)]
        subcmd: StateCmd,
    },

    /// Breakpoint Command
    Breakpoint {
        #[command(subcommand)]
        subcmd: BreakpointCmd,
    },

    /// Stat Command: platform-declared statistics.
    Stat(StatArgs),
}

#[derive(Debug, clap::Subcommand)]
pub enum BreakpointCmd {
    /// Set breakpoint at address (stop when PC hits this address)
    Set {
        /// Breakpoint address (0x/0o/0b/0d prefix or decimal, e.g. 0x80000000)
        #[arg(value_parser = parse_prefixed_uint::<u32>)]
        addr: u32,
    },
    /// Delete breakpoint at address
    Del {
        /// Breakpoint address (0x/0o/0b/0d prefix or decimal, e.g. 0x80000000)
        #[arg(value_parser = parse_prefixed_uint::<u32>)]
        addr: u32,
    },
    /// Print all breakpoints
    Print,
}
