use serde::{Deserialize, Serialize};

pub(crate) const SCHEMA: &str = "nzea-bench/1";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Scorecard {
    pub(crate) schema: String,
    pub(crate) object: Object,
    pub(crate) mode: String,
    pub(crate) difftest: String,
    pub(crate) workload: Workload,
    pub(crate) platform: Platform,
    pub(crate) measurement: Measurement,
    pub(crate) attribution: Option<Attribution>,
    pub(crate) bus: Option<Bus>,
    pub(crate) notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Object {
    pub(crate) name: String,
    pub(crate) kind: String,
    pub(crate) source: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Workload {
    pub(crate) name: String,
    pub(crate) args: String,
    pub(crate) elf_sha256: Option<String>,
    pub(crate) isa: String,
    pub(crate) build: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Platform {
    pub(crate) clock_hz: u64,
    pub(crate) bench_cycle: Option<u64>,
    pub(crate) memory_latency_ns: Option<u64>,
    pub(crate) memory_bandwidth_bytes_per_ns: Option<f64>,
    pub(crate) model: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Measurement {
    pub(crate) steps: u64,
    pub(crate) warmup_steps: u64,
    pub(crate) cycles_per_step: Cycles,
    pub(crate) jitter: Option<f64>,
    pub(crate) deadline: Option<Deadline>,
    #[serde(default)]
    pub(crate) histogram: Vec<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Cycles {
    pub(crate) mean: Option<f64>,
    pub(crate) median: Option<f64>,
    pub(crate) p99: Option<f64>,
    pub(crate) max: Option<u64>,
    pub(crate) min: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Deadline {
    pub(crate) rate_hz: f64,
    pub(crate) miss_rate: f64,
    pub(crate) overrun: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Attribution {
    pub(crate) fetch_wait: f64,
    pub(crate) data_wait: f64,
    pub(crate) compute: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Bus {
    pub(crate) bytes_per_step: u64,
    pub(crate) transactions_per_step: u64,
    pub(crate) avg_wait_cycles: f64,
}
