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
}
