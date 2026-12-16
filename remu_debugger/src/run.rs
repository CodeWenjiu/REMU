use crate::{Debugger, DebuggerError, RunOptions, RunOutcome};
use remu_types::ExitCode;
use std::time::Duration;

pub fn start_all(debuggers: &mut [Debugger]) -> Result<(), DebuggerError> {
    for debugger in debuggers.iter_mut() {
        if !debugger.is_running()
            && let Err(error) = debugger.start(None)
        {
            stop_all(debuggers);
            return Err(error);
        }
    }
    Ok(())
}

pub fn stop_all(debuggers: &[Debugger]) {
    for debugger in debuggers {
        debugger.stop();
    }
}

pub fn wait_all(debuggers: &mut [Debugger]) -> Result<RunOutcome, DebuggerError> {
    let mut outcome = RunOutcome::Done;
    if let [only] = debuggers {
        return only.wait();
    }
    let mut failure = None;
    while debuggers.iter().any(Debugger::is_running) {
        let mut pending = false;
        for index in 0..debuggers.len() {
            match debuggers[index].try_wait() {
                Some(Ok(next)) => {
                    if next.budget_exhausted() {
                        stop_all(debuggers);
                    }
                    outcome = outcome.or_else(next);
                }
                Some(Err(e)) => {
                    stop_all(debuggers);
                    failure.get_or_insert(e);
                }
                None => pending |= debuggers[index].is_running(),
            }
        }
        if pending {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    if let Some(e) = failure {
        return Err(e);
    }
    Ok(outcome)
}

impl RunOptions {
    pub fn finish<E: std::fmt::Display + From<DebuggerError>>(
        &self,
        debuggers: &[Debugger],
        setup: Duration,
        result: Result<RunOutcome, E>,
    ) -> Result<RunOutcome, E> {
        let complete = result.is_ok() && debuggers.iter().all(|d| d.state().complete());
        if let Some(path) = &self.run_report {
            let error = result.as_ref().err().map(ToString::to_string);
            if let Err(failure) = self.write_report(path, debuggers, setup, complete, error) {
                if complete {
                    return Err(failure.into());
                }
                eprintln!("{failure}");
            }
        }
        let outcome = result?;
        if outcome == RunOutcome::ProgramExit(ExitCode::Bad) {
            return Err(DebuggerError::ProgramFailure.into());
        }
        if self != &Self::default() && !complete {
            let reasons = debuggers
                .iter()
                .enumerate()
                .filter(|(_, d)| !d.state().complete())
                .map(|(node, d)| format!("node {node}: {}", d.state().reason()))
                .collect::<Vec<_>>()
                .join("\n");
            return Err(DebuggerError::Incomplete(reasons).into());
        }
        Ok(outcome)
    }

    fn write_report(
        &self,
        path: &std::path::Path,
        debuggers: &[Debugger],
        setup: Duration,
        complete: bool,
        error: Option<String>,
    ) -> Result<(), DebuggerError> {
        let mut nodes = Vec::with_capacity(debuggers.len());
        for (node, d) in debuggers.iter().enumerate() {
            let snapshot = d.run_snapshot()?;
            let m = snapshot.as_ref();
            nodes.push(serde_json::json!({
                "node": node,
                "reason": d.state().reason(),
                "complete": d.state().complete(),
                "model_id": m.and_then(|m| m.model_id.as_ref()),
                "stats": m.and_then(|m| m.stats.as_ref()),
                "stats_error": m.and_then(|m| m.stats_error.as_ref()),
                "mismatch": m.and_then(|m| m.mismatch.as_ref()),
                "history": m.map(|m| &m.history),
                "commits": m.map(|m| m.commits),
                "cycles": m.and_then(|m| m.cycles),
                "last_pc": m.and_then(|m| m.last_pc),
                "simulation_ms": m.map(|m| m.elapsed.as_secs_f64() * 1000.0),
                "rv32imf_checks": m.filter(|m|m.fp_difftest).map(|_|serde_json::json!({
                    "checked":["pc","instruction","next_pc","gpr","trap","fp_trace","fpr","frm","fflags","mstatus.fs"],
                    "unchecked":["memory_address","byte_mask","store_data","mmio"],
                })),
                "compared_commits": m.map(|m| m.compared),
                "mmio_syncs": m.map(|m| m.mmio_syncs),
            }));
        }
        let report = serde_json::json!({
            "schema": "remu-run/1", "complete": complete, "nodes": nodes,
            "setup_ms": setup.as_secs_f64() * 1000.0,
            "max_commits": self.max_commits, "max_cycles": self.max_cycles,
            "max_wall_ms": self.max_wall_ms, "error": error,
        });
        let data = serde_json::to_vec_pretty(&report).expect("JSON values serialize");
        std::fs::write(path, data).map_err(|source| DebuggerError::Report {
            path: path.to_owned(),
            source,
        })
    }
}
