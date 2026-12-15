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
use remu_debugger::{Debugger, DebuggerOption, Interrupt};
use remu_harness::{CpuOption, NodeId, NodeSpawner};
use remu_types::TracerDyn;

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

pub(crate) fn run(
    option: DebuggerOption,
    interrupt: Arc<Interrupt>,
    spawner: Arc<NodeSpawner>,
) -> Result<()> {
    let (msg_tx, msg_rx) = mpsc::channel::<(NodeId, PaneMsg)>();

    let tx_for_tracer = msg_tx.clone();
    let make_tracer = move |id: NodeId, cpu: &CpuOption| -> TracerDyn {
        let tx = tx_for_tracer.clone();
        let sink = Arc::new(move |msg: &str| {
            let _ = tx.send((id, PaneMsg::Tracer(msg.to_string())));
        });
        Rc::new(RefCell::new(CLITracer::with_sink(cpu.isa, sink)))
    };

    let debugger = Debugger::new(option.clone(), make_tracer, interrupt, spawner);
    let mut app = TuiApp::new(debugger, msg_tx, msg_rx, &option);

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
