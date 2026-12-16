use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use anyhow::Result;
use remu_debugger::{CpuOption, Debugger, HaltReason, RunOutcome};
use remu_types::ExitCode;

use crate::boot;
use crate::flow::command::{Command, ContinueTarget, ParsedItem, parse_startup};
use crate::interrupt::Interrupt;
use crate::output::{HubConsole, OutputHub};
use crate::tracer::CLITracer;
use crate::{NodeId, start_all, stop_all};

fn spawn_all(
    cpus: Vec<CpuOption>,
    output: &Arc<OutputHub>,
    interrupt: &Interrupt,
) -> Result<Vec<Debugger>> {
    cpus.into_iter()
        .enumerate()
        .map(|(index, cpu)| {
            let isa = cpu.isa;
            let console = Arc::new(HubConsole::new(Arc::clone(output), NodeId(index)));
            Ok(boot::spawn(
                cpu,
                move || Rc::new(RefCell::new(CLITracer::new(isa))),
                console,
                interrupt,
            )?)
        })
        .collect()
}

pub(crate) fn run(cpus: Vec<CpuOption>, startup: &[String], interrupt: &Interrupt) -> Result<()> {
    let output = Arc::new(OutputHub::new(cpus.len(), Box::new(std::io::stdout())));
    let mut debuggers = spawn_all(cpus, &output, interrupt)?;
    let result = execute(&mut debuggers, &output, startup);
    let flushed = output.flush_all();
    let outcome = result.map_err(|e| {
        eprintln!("startup execution error: {e}");
        anyhow::anyhow!("startup failed")
    })?;
    flushed?;
    match outcome {
        RunOutcome::Stopped(HaltReason::Breakpoint(pc)) => println!("breakpoint at {pc:#010x}"),
        RunOutcome::Stopped(HaltReason::User) => println!("stopped"),
        RunOutcome::ProgramExit(ExitCode::Bad) => anyhow::bail!("program exited with failure"),
        _ => {}
    }
    Ok(())
}

fn wait_all(debuggers: &mut [Debugger]) -> Result<RunOutcome> {
    let mut outcome = RunOutcome::Done;
    for debugger in debuggers.iter_mut() {
        let next = match debugger.wait() {
            Ok(next) => next,
            Err(error) => {
                stop_all(debuggers);
                return Err(error.into());
            }
        };
        outcome = match next {
            RunOutcome::ProgramExit(ExitCode::Bad) => next,
            _ => outcome.or_else(next),
        };
    }
    Ok(outcome)
}

fn execute(
    debuggers: &mut [Debugger],
    output: &OutputHub,
    startup: &[String],
) -> Result<RunOutcome> {
    let mut outcome = RunOutcome::Done;
    let mut focus = 0;
    for item in parse_startup(startup)? {
        let command = match item {
            ParsedItem::Display(text) => {
                println!("{text}");
                continue;
            }
            ParsedItem::Run(command) => command,
        };
        let next = match command {
            Command::Select { node } => {
                if node >= debuggers.len() {
                    anyhow::bail!("no such node: {node}");
                }
                focus = node;
                output.set_focus(NodeId(node));
                output.flush(NodeId(node))?;
                continue;
            }
            Command::Node(cmd) => {
                debuggers[focus].execute(cmd)?;
                continue;
            }
            Command::Step { times } => debuggers[focus].run(Some(times))?,
            Command::Continue {
                target: ContinueTarget::Focus,
            } => debuggers[focus].run(None)?,
            Command::Continue {
                target: ContinueTarget::All,
            } => {
                start_all(debuggers)?;
                wait_all(debuggers)?
            }
            Command::Stop => {
                stop_all(debuggers);
                wait_all(debuggers)?
            }
            Command::Quit => break,
        };
        outcome = outcome.or_else(next);
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use clap::Parser;
    use remu_debugger::{DebuggerError, RunState};
    use remu_state::StateCmd;
    use remu_state::bus::{BusCmd, WriteCommand};

    use super::*;
    use crate::flow::option::DebuggerOption;

    fn two_cpus() -> (Vec<Debugger>, Arc<OutputHub>) {
        let option = DebuggerOption::try_parse_from([
            "remu_tui",
            "--node",
            "dev=mailbox@0x10002000",
            "--node",
            "dev=mailbox@0x10002000",
        ])
        .unwrap();
        let output = Arc::new(OutputHub::new(2, Box::new(std::io::sink())));
        let debuggers = spawn_all(option.cpu_options(), &output, &Interrupt::new()).unwrap();
        (debuggers, output)
    }

    fn load(debugger: &mut Debugger, program: &[u32]) {
        for (index, &value) in program.iter().enumerate() {
            let subcmd = BusCmd::Write {
                subcmd: WriteCommand::U32 {
                    addr: 0x8000_0000 + 4 * index,
                    value,
                },
            };
            debugger
                .execute(remu_debugger::Command::State {
                    subcmd: StateCmd::Bus { subcmd },
                })
                .unwrap();
        }
    }

    #[test]
    fn batch_select_targets_one_node_and_quit_preserves_outcome() {
        let (mut cpus, output) = two_cpus();
        let line =
            "select 1 and state bus write u32 0x80000000 0x6f and step 2 and quit and select 2";
        let result = execute(&mut cpus, &output, &[line.into()]).unwrap();
        assert_eq!(result, RunOutcome::Stopped(HaltReason::StepLimit));
        assert_eq!(cpus[0].state(), RunState::Idle);
        assert_eq!(cpus[1].state(), RunState::Halted(HaltReason::StepLimit));
        let err = execute(&mut cpus, &output, &["select 2".into()]).unwrap_err();
        assert_eq!(err.to_string(), "no such node: 2");
    }

    const GOOD: [u32; 4] = [0x001002b7, 0x5337, 0x55530313, 0x0062a023];
    const BAD: [u32; 4] = [0x001002b7, 0x3337, 0x33330313, 0x0062a023];

    #[test]
    fn failing_exit_wins_in_both_orders_and_modes() {
        for line in ["continue all", "continue and select 1 and continue"] {
            for bad in 0..2 {
                let (mut cpus, output) = two_cpus();
                load(&mut cpus[bad], &BAD);
                load(&mut cpus[1 - bad], &GOOD);
                let outcome = execute(&mut cpus, &output, &[line.into()]).unwrap();
                assert_eq!(outcome, RunOutcome::ProgramExit(ExitCode::Bad));
                assert_eq!(cpus[bad].state(), RunState::Exited(ExitCode::Bad));
                assert_eq!(cpus[1 - bad].state(), RunState::Exited(ExitCode::Good));
            }
        }
    }

    #[test]
    fn stop_reaches_each_cpu_and_pending_replies_are_not_overwritten() {
        let (mut cpus, _) = two_cpus();
        for cpu in &mut cpus {
            load(cpu, &[0x6f]);
        }
        start_all(&mut cpus).unwrap();
        assert!(matches!(
            cpus[0].start(Some(1)),
            Err(DebuggerError::Running)
        ));
        stop_all(&cpus);
        for cpu in &mut cpus {
            assert_eq!(cpu.wait().unwrap(), RunOutcome::Stopped(HaltReason::User));
            assert!(cpu.try_wait().is_none());
        }
    }

    #[test]
    fn mailbox_connects_separate_debuggers() {
        let (mut cpus, _) = two_cpus();
        // Send 0x5555 through the mailbox, then use the received word as the exit code.
        load(
            &mut cpus[0],
            &[0x100022b7, 0x00005337, 0x55530313, 0x0062a223],
        );
        load(
            &mut cpus[1],
            &[0x100022b7, 0x0082a303, 0x001002b7, 0x0062a023],
        );
        assert_eq!(
            cpus[0].run(Some(4)).unwrap(),
            RunOutcome::Stopped(HaltReason::StepLimit)
        );
        assert_eq!(
            cpus[1].run(Some(4)).unwrap(),
            RunOutcome::ProgramExit(ExitCode::Good)
        );
    }
}
