use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use anyhow::Result;
use clap::Parser;

use crate::boot::boot;
use remu_debugger::{
    DebuggerOption, DebuggerRunner, ExitCode, HaltReason, Interrupt, RunOutcome, StartupDecision,
};
use remu_harness::{CpuOption, NodeId, NodeSpawner};
use remu_types::TracerDyn;

remu_macro::mod_prv!(boot, tracer, tui);

use tracer::CLITracer;

fn print_halt(reason: HaltReason) {
    match reason {
        HaltReason::Breakpoint(pc) => println!("breakpoint at {pc:#010x}"),
        HaltReason::User => println!("stopped"),
        HaltReason::StepLimit | HaltReason::Error => {}
    }
}

struct APPRunner;

impl DebuggerRunner for APPRunner {
    fn run(
        self,
        option: DebuggerOption,
        interrupt: Arc<Interrupt>,
        spawner: Arc<NodeSpawner>,
    ) -> Result<()> {
        if !option.batch {
            return tui::run(option, interrupt, spawner);
        }

        let make_tracer =
            |_id: NodeId, cpu: &CpuOption| -> TracerDyn { Rc::new(RefCell::new(CLITracer::new(cpu.isa))) };

        let mut debugger =
            remu_debugger::Debugger::new(option.clone(), make_tracer, interrupt, spawner);

        match debugger.run_startup(&option) {
            StartupDecision::Exit(outcome) => {
                if let RunOutcome::Stopped(reason) = outcome {
                    print_halt(reason);
                }
                if outcome == RunOutcome::ProgramExit(ExitCode::Bad) {
                    return Err(anyhow::anyhow!("program exited with failure"));
                }
                Ok(())
            }
            StartupDecision::ExitErr => Err(anyhow::anyhow!("startup failed")),
            StartupDecision::EnterRepl => Ok(()),
        }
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

    boot(option, APPRunner, interrupt)?;

    Ok(())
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
