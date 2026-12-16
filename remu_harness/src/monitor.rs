use std::time::{Duration, Instant};

use crate::MonitorOptions;

#[derive(Clone, serde::Serialize)]
pub struct Commit {
    pub sequence: u64,
    pub pc: u64,
    pub cycle: Option<u64>,
    pub instruction: Option<u32>,
    pub gpr: Option<(u8, u64)>,
    pub fpr: Option<(u8, u32)>,
    pub comparison: &'static str,
}

#[derive(Clone, Default)]
pub struct RunSnapshot {
    pub commits: u64,
    pub cycles: Option<u64>,
    pub last_pc: Option<u64>,
    pub elapsed: Duration,
    pub compared: u64,
    pub boundary_pc: Option<u64>,
    pub instruction: Option<u32>,
    pub fp_difftest: bool,
    pub mmio_syncs: u64,
    pub model_id: Option<String>,
    pub stats: Option<serde_json::Value>,
    pub stats_error: Option<String>,
    pub mismatch: Option<serde_json::Value>,
    pub capture: remu_simulator::replay::Capture,
    pub digests: Vec<u64>,
    pub digest_truncated: bool,
    pub samples: Vec<(u64, u64, u64)>,
    pub history: std::collections::VecDeque<Commit>,
}

pub(super) struct RunMonitor {
    pub(super) options: MonitorOptions,
    pub(super) snapshot: RunSnapshot,
    digest: std::hash::DefaultHasher,
    window: (Duration, u64, u64),
}

impl RunMonitor {
    pub(super) fn new(options: MonitorOptions) -> Self {
        Self {
            options,
            snapshot: RunSnapshot::default(),
            digest: Default::default(),
            window: Default::default(),
        }
    }

    pub(super) fn record(&mut self, pc: u64, record: Option<remu_simulator::Retirement>) {
        self.snapshot.commits += 1;
        self.snapshot.last_pc = Some(pc);
        if self.options.capture {
            if self.snapshot.history.len() == self.options.history.unwrap_or(64) {
                self.snapshot.history.pop_front();
            }
            let commit = Commit {
                sequence: self.snapshot.commits,
                pc,
                cycle: self.snapshot.cycles,
                instruction: self.snapshot.instruction,
                gpr: record.and_then(|r| r.gpr),
                fpr: record.and_then(|r| r.fp?.write),
                comparison: "unchecked",
            };
            if self.options.reset {
                use std::hash::{Hash, Hasher};
                (pc, commit.cycle, commit.instruction, commit.gpr, commit.fpr)
                    .hash(&mut self.digest);
                if commit.sequence.is_multiple_of(256) {
                    if self.snapshot.digests.len() < 1_048_576 {
                        self.snapshot.digests.push(self.digest.finish());
                    } else {
                        self.snapshot.digest_truncated = true;
                    }
                }
                if let (Some(w), Some(cycle)) = (&self.options.wave, commit.cycle)
                    && (w.first..=w.last).contains(&cycle)
                {
                    self.snapshot
                        .samples
                        .push((commit.sequence, cycle, cycle - w.first));
                }
            }
            self.snapshot.history.push_back(commit);
        }
    }

    pub(super) fn final_digest(&self) -> u64 {
        std::hash::Hasher::finish(&self.digest)
    }

    pub(super) fn budget(&mut self, start: Instant) -> Option<&'static str> {
        if self
            .options
            .max_commits
            .is_some_and(|max| self.snapshot.commits >= max)
        {
            return Some("max_commits");
        }
        if self
            .snapshot
            .cycles
            .zip(self.options.max_cycles)
            .is_some_and(|(n, max)| n >= max)
        {
            return Some("max_cycles");
        }
        if self.options.max_wall.is_some() || self.options.progress.is_some() {
            let elapsed = self.snapshot.elapsed + start.elapsed();
            if self.options.max_wall.is_some_and(|max| elapsed >= max) {
                return Some("max_wall_ms");
            }
            let (time, commits, cycles) = self.window;
            let dt = elapsed - time;
            if self.options.progress.is_some_and(|interval| dt >= interval) {
                let delta = self.snapshot.cycles.map(|n| n - cycles);
                eprintln!(
                    "{}",
                    serde_json::json!({
                        "phase": "simulation", "node": self.options.node, "commits": self.snapshot.commits,
                        "cycles": self.snapshot.cycles, "last_pc": self.snapshot.last_pc,
                        "cycles_per_second": delta.filter(|_| !dt.is_zero()).map(|n| n as f64 / dt.as_secs_f64()),
                        "ipc": delta.filter(|n| *n > 0).map(|n| (self.snapshot.commits - commits) as f64 / n as f64),
                    })
                );
                self.window = (
                    elapsed,
                    self.snapshot.commits,
                    self.snapshot.cycles.unwrap_or_default(),
                );
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use remu_simulator::{FpTrace, Retirement};

    #[test]
    fn history_keeps_absolute_sequence_and_valid_writes() {
        let mut monitor = RunMonitor::new(MonitorOptions {
            capture: true,
            history: Some(2),
            ..Default::default()
        });
        for pc in [4, 8, 12] {
            monitor.record(
                pc,
                Some(Retirement {
                    gpr: Some((5, 1 << 48)),
                    fp: Some(FpTrace {
                        write: Some((0, 0x80000000)),
                        dirty: true,
                    }),
                    ..Default::default()
                }),
            );
        }
        let history = monitor.snapshot.history;
        assert_eq!(history.len(), 2);
        assert_eq!((history[0].sequence, history[1].pc), (2, 12));
        assert_eq!(history[0].gpr, Some((5, 1 << 48)));
        assert_eq!(history[1].fpr, Some((0, 0x80000000)));
    }
}
