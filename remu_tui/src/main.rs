use std::sync::Arc;

use anyhow::Result;
use clap::Parser;
use remu_debugger::{Debugger, DebuggerError};

use crate::flow::option::DebuggerOption;
use crate::interrupt::Interrupt;

use crate::boot::boot;

remu_macro::mod_prv!(batch, boot, flow, interrupt, output, tracer, tui);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct NodeId(usize);

impl std::fmt::Display for NodeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

fn start_all(debuggers: &mut [Debugger]) -> Result<(), DebuggerError> {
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

fn stop_all(debuggers: &[Debugger]) {
    for debugger in debuggers {
        debugger.stop();
    }
}

fn main() -> Result<()> {
    let cli = CliOption::parse();
    if cli.skill {
        print_skill();
        return Ok(());
    }

    let _log_guard: Box<dyn std::any::Any> = if cli.debugger.batch {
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

    boot(option, interrupt)
}

#[derive(clap::Parser)]
#[command(name = "remu_tui", author, version, about)]
struct CliOption {
    #[arg(long)]
    pub skill: bool,

    #[command(flatten)]
    pub debugger: DebuggerOption,
}

fn print_skill() {
    let skill = include_str!("skill.md");
    let version = env!("CARGO_PKG_VERSION");
    print!("{}", skill.replace("{{version}}", version));
}
