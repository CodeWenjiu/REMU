use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use clap::Args as ClapArgs;
use serde::Deserialize;

use crate::model::*;

#[derive(ClapArgs)]
pub(crate) struct Args {
    /// The remu `stat json` document.
    #[arg(long)]
    raw: PathBuf,
    /// Where the `nzea-bench/1` document goes.
    #[arg(long)]
    out: PathBuf,
    /// Object name in the result (core, tile, tile-nocache, …).
    #[arg(long)]
    object: String,
    /// Object kind: core or tile.
    #[arg(long, default_value = "core")]
    kind: String,
    #[arg(long, default_value = "robot_arm")]
    workload: String,
    #[arg(long, default_value = "")]
    args: String,
    #[arg(long, default_value = "riscv32i")]
    isa: String,
    #[arg(long, default_value_t = 50_000_000)]
    clock_hz: u64,
    /// First pair of START/STOP after reset is dropped by the timer.
    #[arg(long, default_value_t = 1)]
    warmup_steps: u64,
    #[arg(long)]
    model: Option<String>,
    #[arg(long)]
    memory_latency_ns: Option<u64>,
    #[arg(long)]
    source: Option<String>,
    #[arg(long)]
    elf_sha256: Option<String>,
    #[arg(long)]
    build: Option<String>,
    #[arg(long, default_value = "full")]
    difftest: String,
    #[arg(long, default_value = "")]
    notes: String,
}

pub(crate) fn run(args: &Args) -> Result<()> {
    let text = std::fs::read_to_string(&args.raw)
        .with_context(|| format!("read {}", args.raw.display()))?;
    let raw: RemuStat =
        serde_json::from_str(&text).with_context(|| format!("parse {}", args.raw.display()))?;
    if raw.schema != "remu-stat/1" {
        bail!("expected schema remu-stat/1, got `{}`", raw.schema);
    }

    let counter = |suffix: &str| -> Option<u64> {
        raw.groups
            .iter()
            .flat_map(|group| &group.entries)
            .find_map(|entry| match entry {
                Entry::Counter { name, value } if name.ends_with(suffix) => Some(*value),
                _ => None,
            })
    };

    let steps = counter("bench_timer_steps").unwrap_or(0);
    let sum = counter("bench_timer_sum").unwrap_or(0);
    let max = counter("bench_timer_max");
    let min = counter("bench_timer_min");
    let histogram: Vec<u64> = (0..32)
        .map(|index| counter(&format!("bench_timer_bucket_{index:02}")).unwrap_or(0))
        .collect();

    let mean = (steps > 0).then(|| sum as f64 / steps as f64);
    let median = quantile(&histogram, 0.5);
    let p99 = quantile(&histogram, 0.99);
    let jitter = match (median, p99) {
        (Some(median), Some(p99)) if median > 0.0 => Some(p99 / median),
        _ => None,
    };

    let card = Scorecard {
        schema: SCHEMA.to_string(),
        object: Object {
            name: args.object.clone(),
            kind: args.kind.clone(),
            source: args.source.clone(),
        },
        mode: "host-observed".to_string(),
        difftest: args.difftest.clone(),
        workload: Workload {
            name: args.workload.clone(),
            args: args.args.clone(),
            elf_sha256: args.elf_sha256.clone(),
            isa: args.isa.clone(),
            build: args.build.clone(),
        },
        platform: Platform {
            clock_hz: args.clock_hz,
            bench_cycle: None,
            memory_latency_ns: args.memory_latency_ns,
            memory_bandwidth_bytes_per_ns: None,
            model: args.model.clone(),
        },
        measurement: Measurement {
            steps,
            warmup_steps: args.warmup_steps,
            cycles_per_step: Cycles {
                mean,
                median,
                p99,
                max,
                min,
            },
            jitter,
            deadline: None,
            histogram,
        },
        attribution: None,
        bus: None,
        notes: args.notes.clone(),
    };

    let json = serde_json::to_string_pretty(&card)?;
    std::fs::write(&args.out, format!("{json}\n"))
        .with_context(|| format!("write {}", args.out.display()))?;

    match mean {
        Some(mean) => println!(
            "{}: {} steps, mean {:.0} cycles ({:.1} ms @ {} Hz)",
            args.object,
            steps,
            mean,
            mean / args.clock_hz as f64 * 1000.0,
            args.clock_hz
        ),
        None => println!("{}: no measured steps", args.object),
    }
    Ok(())
}

#[derive(Deserialize)]
struct RemuStat {
    schema: String,
    groups: Vec<Group>,
}

#[derive(Deserialize)]
struct Group {
    entries: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[allow(dead_code)]
enum Entry {
    Counter {
        name: String,
        value: u64,
    },
    Derived {
        name: String,
        value: Option<f64>,
        unit: String,
        digits: u32,
        display: String,
    },
}

/// Interpolate a rank inside the bucket that holds it. Bucket `i` covers
/// `[2^i, 2^(i+1))`; the last bucket has no upper bound, so it uses `2^32`.
fn quantile(histogram: &[u64], rank: f64) -> Option<f64> {
    let total: u64 = histogram.iter().sum();
    if total == 0 {
        return None;
    }
    let target = (rank * total as f64).max(1.0);
    let mut before = 0u64;
    for (index, &count) in histogram.iter().enumerate() {
        if count == 0 {
            continue;
        }
        if (before + count) as f64 >= target {
            let lower = 2f64.powi(index as i32);
            let upper = if index + 1 == histogram.len() {
                2f64.powi(32)
            } else {
                2f64.powi(index as i32 + 1) - 1.0
            };
            let within = (target - before as f64) / count as f64;
            return Some(lower + within * (upper - lower));
        }
        before += count;
    }
    None
}
