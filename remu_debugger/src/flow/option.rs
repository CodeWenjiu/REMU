use std::path::PathBuf;
use std::time::Duration;

use remu_harness::{CpuOption, MonitorOptions, validate_nzea_options};
use remu_types::Platform;

use crate::{Debugger, DebuggerError};

#[derive(clap::Args, Debug, Clone, Default, PartialEq)]
pub struct RunOptions {
    /// Stop each node after this many commits, across all startup commands.
    #[arg(long, requires = "batch")]
    pub max_commits: Option<u64>,
    /// Stop at the first step boundary at or beyond this cycle (nzea only).
    #[arg(long, requires = "batch")]
    pub max_cycles: Option<u64>,
    /// Limit each node's cumulative simulation time in milliseconds.
    #[arg(long, requires = "batch")]
    pub max_wall_ms: Option<u64>,
    /// Emit per-node JSON progress to stderr during simulation.
    #[arg(long, requires = "batch", value_parser = clap::value_parser!(u64).range(1..))]
    pub progress_ms: Option<u64>,
    /// Write JSON results. Any run option requires successful completion of every node.
    #[arg(long, requires = "batch")]
    pub run_report: Option<PathBuf>,
}

impl RunOptions {
    pub fn validate(&self, cpus: &[CpuOption]) -> Result<(), String> {
        for cpu in cpus {
            if cpu.platform == Platform::Nzea {
                validate_nzea_options(cpu, self.max_commits.is_some())?;
            } else if self.max_cycles.is_some() {
                return Err("--max-cycles requires nzea on every node".into());
            }
        }
        Ok(())
    }

    pub fn configure(&self, debuggers: &mut [Debugger]) -> Result<(), DebuggerError> {
        if self != &Self::default() {
            for (node, debugger) in debuggers.iter_mut().enumerate() {
                debugger.configure_run(MonitorOptions {
                    node,
                    max_commits: self.max_commits,
                    max_cycles: self.max_cycles,
                    max_wall: self.max_wall_ms.map(Duration::from_millis),
                    progress: self.progress_ms.map(Duration::from_millis),
                    capture: self.run_report.is_some(),
                })?;
            }
        }
        Ok(())
    }
}
