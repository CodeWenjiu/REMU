//! Unified statistics interface: platform-declared counters + derived values.
//!
//! The platform owns what it measures, how derived values are computed and how
//! they are ordered/classified; the layers above only render what it returns.
//! For cosim that declaration is the RTL's stats schema (`*.stats.toml`).

use std::path::PathBuf;

pub use remu_types::{StatEntry, StatGroup};

/// The `stat` command: what to select out of the platform's declaration. Like
/// [`StateCmd`](remu_state::StateCmd), it is handed to the platform as-is; the
/// platform owns filtering and ordering.
#[derive(Debug, Clone)]
pub enum StatCmd {
    /// Everything: every counter and derived entry (default, also spelled
    /// `stat print`). Grouping and order come from the platform declaration.
    All,
    /// Raw counters only. Grouping and order come from the platform
    /// declaration.
    Raw,
    /// A query against the platform's declaration: an exact counter or derived
    /// entry name, else a region name (resolution order: entry, then region).
    Query(String),
}

impl StatCmd {
    /// Parse the `stat` argument: `None`/`print` → everything, `raw` → counters
    /// only, anything else → a query resolved against the platform's declaration.
    pub fn from_query(query: Option<&str>) -> Self {
        match query {
            None | Some("print") => StatCmd::All,
            Some("raw") => StatCmd::Raw,
            Some(q) => StatCmd::Query(q.to_string()),
        }
    }
}

/// Parsed `stat` command: what to select and where to send it.
#[derive(Debug, clap::Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct StatArgs {
    #[command(subcommand)]
    pub output: Option<StatOutput>,

    /// What to select: `print` (everything, default), `raw` (counters only),
    /// or a counter / derived entry / region name from the platform's
    /// declaration (cosim: the RTL's stats schema).
    pub query: Option<String>,
}

#[derive(Debug, clap::Subcommand)]
pub enum StatOutput {
    /// Write the selected statistics as JSON to PATH.
    Json {
        #[arg(value_name = "PATH")]
        path: PathBuf,

        /// What to select: `print` (everything, default), `raw` (counters only),
        /// or a counter / derived entry / region name.
        query: Option<String>,
    },
}
