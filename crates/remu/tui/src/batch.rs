use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use anyhow::Result;
use remu_debugger::{CpuOption, Debugger, HaltReason, RunOptions, RunOutcome, wait_all};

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
            Ok(Debugger::spawn(
                cpu,
                move || Rc::new(RefCell::new(CLITracer::new(isa))),
                console,
                interrupt.arm(),
            )?)
        })
        .collect()
}

pub(crate) fn run(
    cpus: Vec<CpuOption>,
    startup: &[String],
    interrupt: &Interrupt,
    options: &RunOptions,
) -> Result<()> {
    let start = std::time::Instant::now();
    let output = Arc::new(OutputHub::new(cpus.len(), Box::new(std::io::stdout())));
    let recording = options.recording(&cpus, startup)?;
    let mut debuggers = spawn_all(cpus, &output, interrupt)?;
    let setup = start.elapsed();
    recording.configure(options, &mut debuggers)?;
    let result = execute(&mut debuggers, &output, startup);
    let startup_failed = result.is_err();
    let flushed = output.flush_all();
    let result = result.and_then(|outcome| {
        flushed?;
        Ok(outcome)
    });
    let outcome = recording
        .finish(options, &debuggers, setup, result)
        .map_err(|error| {
            if startup_failed {
                eprintln!("startup execution error: {error}");
                anyhow::anyhow!("startup failed")
            } else {
                error
            }
        })?;
    match outcome {
        RunOutcome::Stopped(HaltReason::Breakpoint(pc)) => println!("breakpoint at {pc:#010x}"),
        RunOutcome::Stopped(HaltReason::User) => println!("stopped"),
        _ => {}
    }
    Ok(())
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
        if next.budget_exhausted() {
            break;
        }
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use clap::Parser;
    use remu_debugger::{DebuggerError, DebuggerOption, RunState};
    use remu_state::StateCmd;
    use remu_state::bus::{BusCmd, WriteCommand};
    use remu_types::ExitCode;

    use super::*;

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
                assert!(!cpus.iter().all(|cpu| cpu.state().complete()));
            }
        }
    }

    #[test]
    fn breakpoint_does_not_complete_a_batch() {
        let (mut cpus, output) = two_cpus();
        load(&mut cpus[0], &GOOD);
        load(&mut cpus[1], &[0x6f]);
        execute(
            &mut cpus,
            &output,
            &["select 1 and breakpoint set 0x80000000 and continue all".into()],
        )
        .unwrap();
        assert_eq!(cpus[0].state(), RunState::Exited(ExitCode::Good));
        assert_eq!(cpus[1].state().reason(), "breakpoint");
        assert!(!cpus.iter().all(|cpu| cpu.state().complete()));
    }

    #[test]
    fn limits_accumulate_across_commands_and_exit_wins_at_the_boundary() {
        for (max, expected) in [(0, "max_commits"), (3, "max_commits"), (4, "success")] {
            let (mut cpus, output) = two_cpus();
            load(&mut cpus[0], &GOOD);
            RunOptions {
                max_commits: Some(max),
                ..Default::default()
            }
            .configure(&mut cpus)
            .unwrap();
            execute(&mut cpus, &output, &["step 2 and continue".into()]).unwrap();
            assert_eq!(cpus[0].state().reason(), expected);
            let m = cpus[0].run_snapshot().unwrap().unwrap();
            assert_eq!(m.commits, max);
            assert_eq!(m.cycles, None);
            assert_eq!(m.last_pc, (max > 0).then(|| 0x80000000 + 4 * (max - 1)));
        }
    }

    #[test]
    fn mismatch_at_commit_limit_preserves_both_values() {
        let option =
            DebuggerOption::try_parse_from(["remu_tui", "--node", "difftest=remu"]).unwrap();
        let output = Arc::new(OutputHub::new(1, Box::new(std::io::sink())));
        let mut cpus = spawn_all(option.cpu_options(), &output, &Interrupt::new()).unwrap();
        RunOptions {
            max_commits: Some(1),
            run_report: Some("report.json".into()),
            ..Default::default()
        }
        .configure(&mut cpus)
        .unwrap();
        let line = "state bus write u32 0x80000000 0x00100093 and ref-state bus write u32 0x80000000 0x00200093 and continue";
        execute(&mut cpus, &output, &[line.into()]).unwrap_err();
        assert_eq!(cpus[0].state().reason(), "difftest_failure");
        let m = cpus[0].run_snapshot().unwrap().unwrap();
        assert_eq!(m.history[0].pc, 0x80000000);
        let field = &m.mismatch.as_ref().unwrap()["fields"][0];
        assert_eq!(field["expected"], "0x00000002");
        assert_eq!(field["actual"], "0x00000001");
    }

    #[test]
    fn snapshot_queries_leave_the_worker_and_pending_reply_intact() {
        let (mut cpus, _) = two_cpus();
        assert!(cpus[0].run_snapshot().unwrap().is_none());
        let options = RunOptions {
            max_commits: Some(4),
            run_report: Some("report.json".into()),
            ..Default::default()
        };
        options.configure(&mut cpus).unwrap();
        let cpu = &mut cpus[0];
        load(cpu, &GOOD);
        cpu.start(Some(2)).unwrap();
        assert!(matches!(cpu.run_snapshot(), Err(DebuggerError::Running)));
        assert_eq!(
            cpu.wait().unwrap(),
            RunOutcome::Stopped(HaltReason::StepLimit)
        );
        for _ in 0..2 {
            let snapshot = cpu.run_snapshot().unwrap().unwrap();
            assert_eq!(snapshot.commits, 2);
            assert_eq!(snapshot.history.len(), 2);
        }
        assert_eq!(
            cpu.run(None).unwrap(),
            RunOutcome::ProgramExit(ExitCode::Good)
        );
        let snapshot = cpu.run_snapshot().unwrap().unwrap();
        assert_eq!(snapshot.commits, 4);
        assert_eq!(snapshot.history.len(), 4);
        assert_eq!(cpus[1].run_snapshot().unwrap().unwrap().commits, 0);
    }

    #[test]
    fn report_keeps_only_the_last_64_commits() {
        let (mut cpus, _) = two_cpus();
        load(&mut cpus[0], &[0x6f]);
        RunOptions {
            max_commits: Some(90),
            run_report: Some("report.json".into()),
            ..Default::default()
        }
        .configure(&mut cpus)
        .unwrap();
        cpus[0].run(None).unwrap();
        let m = cpus[0].run_snapshot().unwrap().unwrap();
        assert_eq!(m.history.len(), 64);
        assert_eq!(m.history[0].sequence, 27);
        assert_eq!(m.history[63].sequence, 90);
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
