use miette::Diagnostic;
use remu_harness::HarnessError;
use thiserror::Error;

use crate::ParseError;

#[derive(Error, Debug, Diagnostic)]
pub enum DebuggerError {
    #[error("Command expression parse error: {0}")]
    #[diagnostic(transparent)]
    CommandExpr(#[from] ParseError),

    /// clap's rendered message for the failed block.
    #[error("{0}")]
    CommandParse(String),

    #[error("Command execution error: {0}")]
    CommandExec(#[from] HarnessError),

    #[error("CPU is running; stop it first")]
    Running,

    #[error("failed to start CPU thread: {0}")]
    Spawn(#[from] std::io::Error),

    #[error("cannot write run report {path}: {source}")]
    Report {
        path: std::path::PathBuf,
        source: std::io::Error,
    },

    #[error("{0}\nincomplete batch run")]
    Incomplete(String),

    #[error("program exited with failure")]
    ProgramFailure,

    #[error("CPU thread disconnected")]
    Disconnected,
}

impl DebuggerError {
    #[inline(always)]
    pub fn backtrace(&self) -> Option<&std::backtrace::Backtrace> {
        match self {
            DebuggerError::CommandExec(harness) => harness.backtrace(),
            _ => None,
        }
    }

    /// Forward display style decision to the harness layer.
    pub fn style(&self) -> Option<remu_harness::ErrorStyle> {
        match self {
            DebuggerError::CommandExec(harness) => Some(harness.style()),
            _ => None,
        }
    }
}
