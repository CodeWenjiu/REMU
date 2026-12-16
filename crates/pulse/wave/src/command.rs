use std::path::PathBuf;

use clap::builder::styling::{AnsiColor, Styles};

use crate::SerdeRange;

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
pub struct PulseCommand {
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
pub enum Command {
    /// Show waveform metadata (time unit, bounds, format, top-level scopes)
    Info,

    /// List scopes matching a filter (recursive hierarchy traversal)
    Scope(ScopeArgs),

    /// List signals within a scope
    Signal(SignalArgs),

    /// Sample signal values at specific timestamps
    Value(ValueArgs),

    /// Render a waveform window as SVG (with optional event mark lines)
    Plot(PlotArgs),

    /// Compare signals and events by cycle or sampled rows by occurrence
    Diff(DiffArgs),

    /// Evaluate events, sampled rows and reductions over a waveform
    #[command(name = "eval", visible_alias = "property")]
    Property(PropertyArgs),

    /// Run a script of commands in one process (one waveform load, shared
    /// signal cache: N×startup becomes 1×startup + N×instant)
    Batch(BatchArgs),

    /// Print the packaged agent skill markdown
    Skill,
}

#[derive(Debug, clap::Args)]
pub struct ScopeArgs {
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
pub struct SignalArgs {
    /// Target scope path (e.g. "TOP.NzeaTile.icache")
    #[arg(long, value_name = "SCOPE")]
    pub scope: String,
}

#[derive(Debug, clap::Args)]
pub struct ValueArgs {
    /// Target scope path
    #[arg(long, value_name = "SCOPE")]
    pub scope: String,

    /// Sample points: ticks ("100,200,100-200,-100"), unit suffixes ("100c"
    /// = cycle, "100t" = tick, "100ns" = absolute time), or a matched event
    /// ("match(EXPR)" — every tick where EXPR fires; the expression may
    /// contain commas, so this form is never comma-split).
    #[arg(long, value_name = "SPEC", allow_hyphen_values = true)]
    pub at: Vec<String>,

    /// Emit one row per value-change tick (full trace scan) instead of sampling
    /// --at. Mutually exclusive with --at; combines with --radix and --signals.
    #[arg(long, conflicts_with = "at")]
    pub changes: bool,

    /// Comma-separated signal names to sample
    #[arg(long, value_name = "NAMES", value_delimiter = ',')]
    pub signals: Vec<String>,

    /// Radix for multi-bit signals (default: bin). One-bit signals always print 0/1.
    #[arg(long, value_name = "RADIX", default_value = "bin", value_parser = ["bin", "hex", "dec", "oct"])]
    pub radix: String,
}

#[derive(Debug, clap::Args)]
pub struct PlotArgs {
    /// Target scope path (e.g. "TOP.NzeaTile.icache"; '*' glob allowed)
    #[arg(long, value_name = "SCOPE")]
    pub scope: String,

    /// Comma-separated signal names to draw
    #[arg(long, value_name = "NAMES", value_delimiter = ',')]
    pub signals: Vec<String>,

    /// Cycle window, e.g. "0-100", "500-", "~50" (default: full trace)
    #[arg(long, value_name = "FROM-TO", allow_hyphen_values = true)]
    pub cycles: Option<SerdeRange<u64>>,

    /// Tick window, e.g. "5330-5410" (bare numbers = ticks); conflicts with --cycles
    #[arg(
        long,
        value_name = "FROM-TO",
        allow_hyphen_values = true,
        conflicts_with = "cycles"
    )]
    pub at: Option<SerdeRange<u64>>,

    /// Horizontal pixels per sample (default: 8)
    #[arg(long, value_name = "PX", default_value_t = 8.0)]
    pub px_per_sample: f64,

    /// Event expression drawn as a mark line/band (repeatable; same language
    /// as --eval)
    #[arg(long, value_name = "EXPR")]
    pub mark: Vec<String>,

    /// Write the SVG to this file instead of stdout
    #[arg(long, value_name = "FILE")]
    pub out: Option<PathBuf>,
}

#[derive(Debug, clap::Args)]
pub struct DiffArgs {
    #[arg(
        value_name = "SCRIPT.pulse",
        help = "Read definitions, functions and emit statements before any --eval expressions"
    )]
    pub script: Option<String>,

    /// First waveform (e.g. the reference / pass run)
    #[arg(long, value_name = "FILE")]
    pub wave_a: std::path::PathBuf,

    /// Second waveform (e.g. the modified / fail run)
    #[arg(long, value_name = "FILE")]
    pub wave_b: std::path::PathBuf,

    /// Target scope path in both waveforms (default: top-level scope;
    /// '*' glob allowed)
    #[arg(long, value_name = "SCOPE")]
    pub scope: Option<String>,

    /// Comma-separated signal names to compare cycle by cycle
    #[arg(long, value_name = "NAMES", value_delimiter = ',')]
    pub signals: Vec<String>,

    /// Bind a .pulse file or inline definition in both waves (repeatable)
    #[arg(long, num_args = 3, value_names = ["SOURCE", "SCOPE", "NAME"])]
    pub event: Vec<String>,

    /// Compare events by cycle or sample(event, fields...) by occurrence (repeatable)
    #[arg(long, value_name = "EXPR")]
    pub eval: Vec<String>,

    /// Cycle window applied to both waves, e.g. "0-100", "500-", "~50"
    #[arg(long, value_name = "FROM-TO", allow_hyphen_values = true)]
    pub cycles: Option<SerdeRange<u64>>,
}

#[derive(Debug, clap::Args)]
pub struct PropertyArgs {
    #[arg(
        value_name = "SCRIPT.pulse",
        help = "Read definitions, functions and emit statements before any --eval expressions"
    )]
    pub script: Option<String>,

    /// Target scope path (default: top-level scope)
    #[arg(long, value_name = "SCOPE")]
    pub scope: Option<String>,

    /// Clock edge expression (default: "posedge clock" — auto-falls back to
    /// treating every time-table entry as a cycle when the scope has no clock,
    /// e.g. ILA VCD exports)
    #[arg(long, value_name = "EDGE")]
    pub on: Option<String>,

    /// Event, sample, duration or aggregate expression (repeatable)
    #[arg(long, value_name = "EXPR")]
    pub eval: Vec<String>,

    /// Event definitions: SOURCE SCOPE NAME (repeatable). SOURCE is a .pulse file
    /// or an inline "name = expr" string; quote it when it contains spaces.
    /// SCOPE accepts a '*' pattern that must match exactly one scope.
    #[arg(long, num_args = 3, value_names = ["SOURCE", "SCOPE", "NAME"])]
    pub event: Vec<String>,

    /// Cycle range, e.g. "0-100", "500-", "-100" (default: full trace)
    #[arg(long, value_name = "FROM-TO", allow_hyphen_values = true)]
    pub cycles: Option<SerdeRange<u64>>,

    /// Return at most the first N matches (truncated after evaluation)
    #[arg(long, value_name = "N")]
    pub max: Option<usize>,

    /// Print match counts instead of ranges (mutually exclusive with --max)
    #[arg(long)]
    pub count: bool,

    /// Sample a signal value at every match (repeatable; single --eval only).
    /// Point matches sample at their cycle; range matches (~~) sample at the
    /// range start.
    #[arg(long, value_name = "NAME")]
    pub sample: Vec<String>,

    /// Radix for --sample values (default: hex)
    #[arg(long, value_name = "RADIX", default_value = "hex", value_parser = ["bin", "hex", "dec", "oct"])]
    pub radix: String,
}

#[derive(Debug, clap::Args)]
pub struct BatchArgs {
    /// Read a file or execute stdin one line at a time until EOF ('-' by default)
    #[arg(value_name = "SCRIPT", default_value = "-")]
    pub script: String,

    /// Continue executing after a command fails (default: stop on the first
    /// error, like a shell script; exit code then reports the failure)
    #[arg(long)]
    pub keep_going: bool,
}

#[derive(Debug, Clone)]
pub struct EventDef {
    pub source: String,
    pub scope: String,
    pub name: String,
}

impl EventDef {
    /// Group flat `--event` tokens into `(source, scope, name)` triples.
    ///
    /// clap consumes three values per `--event` occurrence; the source value
    /// may contain spaces when quoted, so splitting happens here rather than
    /// in a `FromStr`.
    pub fn from_tokens(tokens: &[String]) -> Result<Vec<EventDef>, String> {
        if !tokens.len().is_multiple_of(3) {
            return Err(format!(
                "expected SOURCE SCOPE NAME triples, got {} --event values",
                tokens.len()
            ));
        }
        Ok(tokens
            .chunks(3)
            .map(|t| EventDef {
                source: t[0].clone(),
                scope: t[1].clone(),
                name: t[2].clone(),
            })
            .collect())
    }
}
