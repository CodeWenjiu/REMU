remu_macro::mod_prv!(app, completer, highlighter, input, pane, validator, view);

use std::cell::RefCell;
use std::io;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use anyhow::Result;
use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, KeyboardEnhancementFlags,
    PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use remu_debugger::{CpuOption, Debugger};

use crate::NodeId;
use crate::interrupt::Interrupt;

use crate::tracer::CLITracer;
use app::{PaneMsg, TuiApp};

struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> Result<Self> {
        enable_raw_mode()?;
        execute!(
            io::stdout(),
            EnterAlternateScreen,
            EnableMouseCapture,
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES),
        )?;
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = execute!(
            io::stdout(),
            PopKeyboardEnhancementFlags,
            LeaveAlternateScreen,
            DisableMouseCapture,
        );
        let _ = disable_raw_mode();
    }
}

fn install_panic_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = execute!(
            io::stdout(),
            PopKeyboardEnhancementFlags,
            LeaveAlternateScreen,
            DisableMouseCapture,
        );
        let _ = disable_raw_mode();
        prev(info);
    }));
}

fn build_app(cpus: Vec<CpuOption>, startup: &[String], interrupt: &Interrupt) -> Result<TuiApp> {
    let (msg_tx, msg_rx) = mpsc::channel();
    let mut debuggers = Vec::with_capacity(cpus.len());
    let mut panes = Vec::with_capacity(cpus.len());
    for (index, cpu) in cpus.into_iter().enumerate() {
        let id = NodeId(index);
        let isa = cpu.isa;
        let tx = msg_tx.clone();
        let sink = Arc::new(move |msg: &str| {
            let _ = tx.send((id, PaneMsg::Tracer(msg.to_string())));
        });
        let console = Arc::new(app::TuiConsole::new(id, msg_tx.clone()));
        panes.push(pane::PaneState::new(id, cpu.platform));
        debuggers.push(Debugger::spawn(
            cpu,
            move || Rc::new(RefCell::new(CLITracer::with_sink(isa, sink))),
            console,
            interrupt.arm(),
        )?);
    }
    Ok(TuiApp::new(debuggers, msg_rx, panes, startup))
}

pub(crate) fn run(cpus: Vec<CpuOption>, startup: &[String], interrupt: &Interrupt) -> Result<()> {
    let mut app = build_app(cpus, startup, interrupt)?;
    install_panic_hook();
    let _guard = TerminalGuard::enter()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    let tick = Duration::from_millis(16);
    while !app.should_quit {
        app.drain_messages();
        app.poll_nodes();
        terminal.draw(|frame| view::draw(frame, &mut app))?;

        if event::poll(tick)? {
            loop {
                let ev = event::read()?;
                app.handle_event(ev);
                if app.should_quit || !event::poll(Duration::ZERO)? {
                    break;
                }
            }
        }
    }

    app.shutdown();
    Ok(())
}
