use std::path::PathBuf;

use clap::builder::styling::{AnsiColor, Styles};

use pulse_wave::{DiffArgs, PlotArgs, PropertyArgs, ValueArgs};

#[derive(clap::Parser, Debug)]
#[command(
    author,
    version,
    about,
    styles = Styles::styled()
        .header(AnsiColor::Green.on_default().bold())
        .usage(AnsiColor::Green.on_default().bold())
        .literal(AnsiColor::Blue.on_default().bold())
        .placeholder(AnsiColor::Cyan.on_default())
)]
pub(crate) struct PulseCommand {
    /// Path to VCD/FST waveform file (default: $NZEA_TRACE_FST)
    #[arg(long, value_name = "FILE", env = "NZEA_TRACE_FST", global = true)]
    pub wave: Option<PathBuf>,

    /// Output machine-readable JSON instead of human-readable text
    #[arg(long, global = true)]
    pub json: bool,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, clap::Subcommand)]
pub(crate) enum Command {
    /// Show waveform metadata (time unit, bounds, format, top-level scopes)
    Info,

    /// List scopes matching a filter (recursive hierarchy traversal)
    Scope(ScopeArgs),

    /// List signals within a scope
    Signal(SignalArgs),

    /// Sample signal values at specific timestamps
    Value(Query<ValueArgs>),

    /// Render a waveform window as SVG (with optional event mark lines)
    Plot(Query<PlotArgs>),

    /// Compare signals and events by cycle or sampled rows by occurrence
    Diff(Compare),

    /// Evaluate events, sampled rows and reductions over a waveform
    #[command(name = "eval", visible_alias = "property")]
    Property(Query<PropertyArgs>),

    /// Run a script of commands in one process (one waveform load, shared
    /// signal cache: N×startup becomes 1×startup + N×instant)
    Batch(BatchArgs),

    /// Print the packaged agent skill markdown
    Skill,
}

#[derive(Debug, clap::Args)]
pub(crate) struct ScopeArgs {
    /// Root scope to expand from (default: top-level scope)
    #[arg(long, value_name = "PATH")]
    pub root: Option<String>,

    /// Maximum expansion depth from root (default: 2)
    #[arg(long, value_name = "N", default_value = "2")]
    pub depth: u32,

    /// Substring filter for scope names
    #[arg(long, value_name = "TERM")]
    pub filter: Option<String>,

    /// Output flat full-path list (for piping)
    #[arg(long)]
    pub flat: bool,
}

#[derive(Debug, clap::Args)]
pub(crate) struct SignalArgs {
    /// Target scope path (e.g. "TOP.NzeaTile.icache")
    #[arg(long, value_name = "SCOPE")]
    pub scope: String,
}

#[derive(Debug, clap::Args)]
pub(crate) struct Query<T: clap::Args> {
    #[command(flatten)]
    pub args: T,

    #[arg(
        long,
        value_name = "FILE",
        help = "Enable nzea semantics using the specified trace.json"
    )]
    pub trace: Option<PathBuf>,

    #[arg(
        long,
        value_name = "NAME",
        requires = "trace",
        help = "Bind this nzea module to the main scope"
    )]
    pub module: Option<String>,
}

#[derive(Debug, clap::Args)]
pub(crate) struct Compare {
    #[command(flatten)]
    pub args: DiffArgs,

    #[arg(
        long,
        value_name = "FILE",
        help = "nzea trace.json for the first waveform"
    )]
    pub trace_a: Option<PathBuf>,

    #[arg(
        long,
        value_name = "FILE",
        help = "nzea trace.json for the second waveform"
    )]
    pub trace_b: Option<PathBuf>,

    #[arg(
        long,
        value_name = "NAME",
        requires_all = ["trace_a", "trace_b"],
        help = "Bind this nzea module to both main scopes"
    )]
    pub module: Option<String>,
}

#[derive(Debug, clap::Args)]
pub(crate) struct BatchArgs {
    /// Read a file or execute stdin one line at a time until EOF ('-' by default)
    #[arg(value_name = "SCRIPT", default_value = "-")]
    pub script: String,

    /// Continue executing after a command fails (default: stop on the first
    /// error, like a shell script; exit code then reports the failure)
    #[arg(long)]
    pub keep_going: bool,
}
