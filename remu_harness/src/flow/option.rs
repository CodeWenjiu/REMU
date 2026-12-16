use std::time::Duration;

#[derive(Default)]
pub struct MonitorOptions {
    pub node: usize,
    pub max_commits: Option<u64>,
    pub max_cycles: Option<u64>,
    pub max_wall: Option<Duration>,
    pub progress: Option<Duration>,
    pub history: Option<usize>,
    pub capture: bool,
    pub reset: bool,
    pub wave: Option<remu_simulator::replay::WaveWindow>,
    pub expected_model: Option<String>,
    pub events: Option<Vec<remu_simulator::replay::Event>>,
    pub digests: Option<Vec<u64>>,
}
