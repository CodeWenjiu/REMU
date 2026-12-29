use std::sync::Arc;

use anyhow::Result;
use clap::Parser;
use remu_debugger::{start_all, stop_all};

use crate::flow::option::CliOption;
use crate::interrupt::Interrupt;

remu_macro::mod_prv!(batch, flow, interrupt, output, tracer, tui);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct NodeId(usize);

impl std::fmt::Display for NodeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

fn main() -> Result<()> {
    let cli = CliOption::parse();
    if cli.skill {
        print_skill();
        return Ok(());
    }

    let _log_guard: Box<dyn std::any::Any> = if cli.batch {
        Box::new(remu_logger::set_logger("target/logs", "remu.log")?)
    } else {
        Box::new(remu_logger::set_file_logger("target/logs", "remu.log")?)
    };

    let option = cli.debugger;

    let interrupt = Interrupt::new();
    let interrupt_clone = Arc::clone(&interrupt);
    ctrlc::set_handler(move || {
        interrupt_clone.trip();
    })
    .expect("setting Ctrl+C handler");

    let Some(cpus) = option.prepare().map_err(anyhow::Error::msg)? else {
        return Ok(());
    };
    if cli.batch {
        batch::run(cpus, &option.startup, &interrupt, &option.run)
    } else {
        tui::run(cpus, &option.startup, &interrupt)
    }
}

fn print_skill() {
    let skill = include_str!("skill.md");
    let version = env!("CARGO_PKG_VERSION");
    print!("{}", skill.replace("{{version}}", version));
}
