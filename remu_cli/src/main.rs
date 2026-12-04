use anyhow::Result;
use cfonts::{Colors, Fonts, Options, render};
use clap::Parser;
use colored::Colorize;
use nu_ansi_term::{Color, Style};
use reedline::{
    ColumnarMenu, DefaultHinter, Emacs, FileBackedHistory, KeyCode, KeyModifiers, MenuBuilder,
    Reedline, ReedlineEvent, ReedlineMenu, SearchFilter, SearchQuery, Signal,
    default_emacs_keybindings,
};
use std::sync::Arc;

use crate::boot::boot;
use remu_debugger::{
    DebuggerError, DebuggerOption, DebuggerRunner, ErrorStyle, ExitCode, HaltReason, Interrupt,
    PlatformConfig, RunOutcome, StartupDecision,
};
use remu_types::{Platform, TracerDyn};
use std::error::Error;
use std::{cell::RefCell, rc::Rc};

remu_macro::mod_prv!(boot, reedline_support, tracer);

use reedline_support::{RemuCompleter, RemuHighlighter, RemuValidator, get_prompt};
use tracer::CLITracer;

fn get_editor(platform: Platform) -> Reedline {
    let history = Box::new(
        FileBackedHistory::with_file(300, "target/cli-history.txt".into())
            .expect("Error configuring history with file"),
    );

    let (graph, root) = remu_debugger::get_command_graph();

    let completer = Box::new(RemuCompleter::new(graph.clone(), root));
    let highlighter = Box::new(RemuHighlighter::new(graph, root));
    let completion_menu = Box::new(
        ColumnarMenu::default()
            .with_name("completion_menu")
            .with_columns(8)
            .with_column_width(None)
            .with_column_padding(0),
    );
    let mut keybindings = default_emacs_keybindings();
    keybindings.add_binding(
        KeyModifiers::NONE,
        KeyCode::Tab,
        ReedlineEvent::UntilFound(vec![
            ReedlineEvent::Menu("completion_menu".to_string()),
            ReedlineEvent::MenuNext,
        ]),
    );
    keybindings.add_binding(
        KeyModifiers::SHIFT,
        KeyCode::BackTab,
        ReedlineEvent::UntilFound(vec![
            ReedlineEvent::Menu("completion_menu".to_string()),
            ReedlineEvent::MenuPrevious,
        ]),
    );

    let edit_mode = Box::new(Emacs::new(keybindings));

    Reedline::create()
        .with_history(history)
        .with_highlighter(highlighter)
        .with_completer(completer)
        .with_quick_completions(true)
        .with_validator(Box::new(RemuValidator::new(
            format!("{} ", platform.as_str()).len() + 2,
        )))
        .with_menu(ReedlineMenu::EngineCompleter(completion_menu))
        .with_edit_mode(edit_mode)
        .with_hinter(Box::new(
            DefaultHinter::default().with_style(Style::new().italic().fg(Color::LightGray)),
        ))
}

fn print_halt(reason: HaltReason) {
    match reason {
        HaltReason::Breakpoint(pc) => println!("breakpoint at {pc:#010x}"),
        HaltReason::User => println!("stopped"),
        HaltReason::StepLimit | HaltReason::Error => {}
    }
}

fn hello() {
    let output = render(Options {
        text: String::from("remu"),
        font: Fonts::FontSimple,
        colors: vec![Colors::Yellow],
        ..Options::default()
    });

    println!();
    println!("{}", "welcome to".magenta());
    println!("{}", output.text);
}

struct APPRunner;

impl DebuggerRunner for APPRunner {
    fn run_with_config<C: PlatformConfig>(
        self,
        option: DebuggerOption,
        interrupt: Arc<Interrupt>,
    ) -> anyhow::Result<()> {
        let isa = option.isa;
        let make_tracer = move || -> TracerDyn { Rc::new(RefCell::new(CLITracer::new(isa))) };

        let mut debugger =
            remu_debugger::Debugger::<C>::new(option.clone(), make_tracer, interrupt);

        // Run startup commands; the decision is made inside run_startup based on --batch.
        match debugger.run_startup(&option) {
            StartupDecision::Exit(outcome) => {
                if let RunOutcome::Stopped(reason) = outcome {
                    print_halt(reason);
                }
                // A program that reported failure has no other signal in batch mode:
                // the REPL-flavoured `BAD EXIT` line is not printed there.
                if outcome == RunOutcome::ProgramExit(ExitCode::Bad) {
                    return Err(anyhow::anyhow!("program exited with failure"));
                }
                return Ok(());
            }
            StartupDecision::ExitErr => {
                return Err(anyhow::anyhow!("startup failed"));
            }
            StartupDecision::EnterRepl => {}
        }

        let mut line_editor = get_editor(option.platform);

        if option.startup.is_empty() {
            hello();
        }

        loop {
            let prompt = get_prompt(option.platform, debugger.focus());
            let sig = line_editor.read_line(&prompt);
            match sig {
                Ok(Signal::Success(buffer)) => {
                    let to_run = if buffer.trim().is_empty() {
                        line_editor
                            .history()
                            .search(SearchQuery::last_with_search(SearchFilter::anything(
                                line_editor.get_history_session_id(),
                            )))
                            .ok()
                            .and_then(|v| v.into_iter().next())
                            .map(|h| h.command_line)
                            .unwrap_or(buffer)
                    } else {
                        buffer
                    };
                    if !to_run.trim().is_empty() {
                        match debugger.execute_line(to_run) {
                            Ok(RunOutcome::ProgramExit(exit_code)) => match exit_code {
                                ExitCode::Good => println!("{}", "GOOD EXIT".green()),
                                ExitCode::Bad => println!("{}", "BAD EXIT".red()),
                            },
                            Ok(RunOutcome::Done) => {}
                            Ok(RunOutcome::Stopped(reason)) => print_halt(reason),
                            Err(e) => {
                                if matches!(&e, DebuggerError::ExitRequested) {
                                    println!("{}", "Quiting...".cyan());
                                    break;
                                }
                                match e.style() {
                                    Some(ErrorStyle::Trap) => {
                                        eprintln!("{e}");
                                    }
                                    Some(ErrorStyle::Diagnostic) => {
                                        eprintln!("{e}");
                                        let mut src: Option<&(dyn Error + 'static)> = e.source();
                                        while let Some(s) = src {
                                            eprintln!("  caused by: {}", s);
                                            src = s.source();
                                        }
                                        if let Some(bt) = e.backtrace() {
                                            eprintln!("\nStack backtrace:\n{bt}");
                                        }
                                    }
                                    None => {
                                        eprintln!("{e}");
                                    }
                                }
                            }
                        }
                    }
                }
                Ok(Signal::CtrlD) => {
                    println!("{}", "Quiting...".cyan());
                    break;
                }
                _ => {}
            }
        }
        Ok(())
    }
}

fn main() -> Result<()> {
    let _guard = remu_logger::set_logger("target/logs", "remu.log")?;

    let cli = CliOption::parse();
    if cli.skill {
        print_skill();
        return Ok(());
    }

    let option = cli.debugger;
    if option.node.len() > 1 && option.platform == Platform::Nzea {
        anyhow::bail!(
            "multiple --node processors are not supported on nzea yet: its DPI context is process-global"
        );
    }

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
#[command(name = "remu_cli", author, version, about)]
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
