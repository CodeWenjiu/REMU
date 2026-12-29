#![cfg_attr(any(target_os = "none", target_os = "rcore"), no_std, no_main)]
#![allow(unexpected_cfgs)]

#[macro_use]
extern crate alloc;

remu_macro::mod_pub!(crate, inference);
use app_hal::entry;
use app_hal::exit_success;

use crate::inference::MnistInference;

/// Inference backend: [`crate::inference::WeightedInference`] (CPU + embedded weights).
type Engine = crate::inference::WeightedInference;

static BENCHMARK_MODE: bool = false;

#[entry]
fn main() -> ! {
    // `init()` 内含 `pre_main_init()`，并初始化全局堆；分配前必须调用。
    app_hal::init();

    let infer = Engine::new();

    // Run benchmarks based on mode
    if BENCHMARK_MODE {
        // Benchmark-only mode - skip accuracy testing
        app_hal::println!("=== BENCHMARK-ONLY MODE ===");

        infer.detailed_performance_analysis();
        app_hal::println!();

        // Run full inference benchmark
        infer.run_benchmark();

        exit_success()
    } else {
        // Normal mode - run quick benchmark then accuracy test
        app_hal::println!("=== QUICK BENCHMARK ===");
        infer.run_benchmark();
        app_hal::println!();
    }

    infer.test();
    exit_success()
}
