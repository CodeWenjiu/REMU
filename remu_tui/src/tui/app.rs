use std::error::Error;
use std::io;
use std::sync::mpsc::{self, Receiver, Sender};

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEvent, MouseEventKind,
};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use remu_debugger::{Console, Debugger, DebuggerError, ErrorStyle, HaltReason, RunOutcome};
use remu_types::ExitCode;

use crate::flow::command::{
    Command, ContinueTarget, ParsedItem, get_command_graph, parse_command_line, parse_startup,
};
use crate::{NodeId, start_all, stop_all};

use super::completer::RemuCompleter;
use super::highlighter::RemuHighlighter;
use super::input::InputAction;
use super::pane::PaneState;

pub(super) enum PaneMsg {
    Uart(Vec<u8>),
    Tracer(String),
}

pub(super) struct TuiConsole {
    node: NodeId,
    tx: Sender<(NodeId, PaneMsg)>,
}

impl TuiConsole {
    pub(super) fn new(node: NodeId, tx: Sender<(NodeId, PaneMsg)>) -> Self {
        Self { node, tx }
    }
}

impl Console for TuiConsole {
    fn write(&self, bytes: &[u8]) -> io::Result<()> {
        let _ = self.tx.send((self.node, PaneMsg::Uart(bytes.to_vec())));
        Ok(())
    }
}

struct Pending {
    pane: usize,
    wait: ContinueTarget,
    items: std::vec::IntoIter<ParsedItem>,
}

pub(super) struct TuiApp {
    pub(super) debuggers: Vec<Debugger>,
    pending: Vec<Pending>,
    pub(super) panes: Vec<PaneState>,
    pub(super) focused: usize,
    pub(super) zoomed: bool,
    pub(super) last_pane_rects: Vec<(usize, Rect)>,
    pub(super) completer: RemuCompleter,
    pub(super) highlighter: RemuHighlighter,
    msg_rx: Receiver<(NodeId, PaneMsg)>,
    pub(super) should_quit: bool,
}

impl TuiApp {
    pub(super) fn new(
        debuggers: Vec<Debugger>,
        msg_rx: Receiver<(NodeId, PaneMsg)>,
        panes: Vec<PaneState>,
        startup: &[String],
    ) -> Self {
        let (graph, root) = get_command_graph();
        let completer = RemuCompleter::new(graph.clone(), root);
        let highlighter = RemuHighlighter::new(graph, root);

        let mut app = Self {
            debuggers,
            pending: Vec::new(),
            panes,
            focused: 0,
            zoomed: false,
            last_pane_rects: Vec::new(),
            completer,
            highlighter,
            msg_rx,
            should_quit: false,
        };

        match parse_startup(startup) {
            Ok(items) => app.dispatch_items(0, items),
            Err(e) => app.push_error(0, &e),
        }
        app
    }

    pub(super) fn drain_messages(&mut self) {
        const MAX_PER_TICK: usize = 2048;
        for _ in 0..MAX_PER_TICK {
            match self.msg_rx.try_recv() {
                Ok((id, PaneMsg::Uart(bytes))) => {
                    if let Some(pane) = self.panes.get_mut(id.0) {
                        pane.push_uart_bytes(&bytes);
                    }
                }
                Ok((id, PaneMsg::Tracer(text))) => {
                    if let Some(pane) = self.panes.get_mut(id.0) {
                        pane.push_ansi_block(&text);
                    }
                }
                Err(mpsc::TryRecvError::Empty | mpsc::TryRecvError::Disconnected) => break,
            }
        }
    }

    pub(super) fn poll_nodes(&mut self) {
        for idx in 0..self.panes.len() {
            if let Some(result) = self.debuggers[idx].try_wait() {
                let continue_queue = match result {
                    Ok(RunOutcome::ProgramExit(code)) => {
                        let (label, color) = match code {
                            ExitCode::Good => ("GOOD EXIT", Color::Green),
                            ExitCode::Bad => ("BAD EXIT", Color::Red),
                        };
                        self.panes[idx].push_status(
                            label,
                            Style::default().fg(color).add_modifier(Modifier::BOLD),
                        );
                        code == ExitCode::Good
                    }
                    Ok(RunOutcome::Stopped(HaltReason::Breakpoint(pc))) => {
                        self.panes[idx].push_status(
                            &format!("breakpoint at {pc:#010x}"),
                            Style::default().fg(Color::Yellow),
                        );
                        false
                    }
                    Ok(RunOutcome::Stopped(HaltReason::User)) => {
                        self.panes[idx].push_status("stopped", Style::default().fg(Color::Yellow));
                        false
                    }
                    Ok(RunOutcome::Stopped(HaltReason::StepLimit)) | Ok(RunOutcome::Done) => true,
                    Ok(RunOutcome::Stopped(HaltReason::Error)) => false,
                    Err(e) => {
                        self.push_error(idx, &e);
                        false
                    }
                };
                if !continue_queue {
                    self.pending
                        .retain(|chain| chain.wait == ContinueTarget::Focus && chain.pane != idx);
                }
            }
        }
        let mut pending = std::mem::take(&mut self.pending);
        pending.retain_mut(|chain| {
            if self.should_quit {
                return false;
            }
            let waiting = match chain.wait {
                ContinueTarget::Focus => self.debuggers[chain.pane].is_running(),
                ContinueTarget::All => self.any_running(),
            };
            waiting || self.advance(chain)
        });
        self.pending = pending;
    }

    pub(super) fn handle_event(&mut self, event: Event) {
        match event {
            Event::Key(key) if key.kind != KeyEventKind::Release => self.handle_key(key),
            Event::Mouse(mouse) => self.handle_mouse(mouse),
            _ => {}
        }
    }

    fn handle_mouse(&mut self, mouse: MouseEvent) {
        let hit = self.last_pane_rects.iter().find_map(|&(idx, rect)| {
            if mouse.column >= rect.x
                && mouse.column < rect.x + rect.width
                && mouse.row >= rect.y
                && mouse.row < rect.y + rect.height
            {
                Some(idx)
            } else {
                None
            }
        });

        match mouse.kind {
            MouseEventKind::Down(_) => {
                if let Some(idx) = hit {
                    self.focused = idx;
                }
            }
            MouseEventKind::ScrollUp => {
                let target = hit.unwrap_or(self.focused);
                if let Some(pane) = self.panes.get_mut(target) {
                    pane.scroll_up(3);
                }
            }
            MouseEventKind::ScrollDown => {
                let target = hit.unwrap_or(self.focused);
                if let Some(pane) = self.panes.get_mut(target) {
                    pane.scroll_down(3);
                }
            }
            _ => {}
        }
    }

    fn handle_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);

        match key.code {
            KeyCode::Char('q') if ctrl => {
                self.should_quit = true;
                return;
            }
            KeyCode::Char('d') if ctrl => {
                if self.panes[self.focused].input.is_empty() {
                    self.should_quit = true;
                }
                return;
            }
            KeyCode::Char('c') if ctrl => {
                let debugger = &self.debuggers[self.focused];
                if debugger.is_running() {
                    debugger.stop();
                } else if self.any_running() {
                    stop_all(&self.debuggers);
                } else {
                    self.panes[self.focused].input.clear();
                }
                return;
            }
            KeyCode::Char('z') if alt => {
                if self.panes.len() > 1 {
                    self.zoomed = !self.zoomed;
                }
                return;
            }
            KeyCode::F(5) => {
                if let Err(e) = start_all(&mut self.debuggers) {
                    self.push_error(self.focused, &e);
                }
                return;
            }
            KeyCode::Left if ctrl && alt => {
                self.move_focus(FocusDir::Left);
                return;
            }
            KeyCode::Right if ctrl && alt => {
                self.move_focus(FocusDir::Right);
                return;
            }
            KeyCode::Up if ctrl && alt => {
                self.move_focus(FocusDir::Up);
                return;
            }
            KeyCode::Down if ctrl && alt => {
                self.move_focus(FocusDir::Down);
                return;
            }
            KeyCode::PageUp => {
                self.panes[self.focused].scroll_up(10);
                return;
            }
            KeyCode::PageDown => {
                self.panes[self.focused].scroll_down(10);
                return;
            }
            KeyCode::Up if shift => {
                self.panes[self.focused].scroll_up(3);
                return;
            }
            KeyCode::Down if shift => {
                self.panes[self.focused].scroll_down(3);
                return;
            }
            _ => {}
        }

        let action = self.panes[self.focused]
            .input
            .handle_key(key, &self.completer);
        if let InputAction::Submit(line) = action {
            let idx = self.focused;
            self.panes[idx].scroll_to_bottom();
            self.panes[idx].push_command_echo(&line);
            match parse_command_line(&line) {
                Ok(items) => self.dispatch_items(idx, items),
                Err(e) => self.push_error(idx, &e),
            }
        }
    }

    fn dispatch_items(&mut self, pane: usize, items: Vec<ParsedItem>) {
        let mut chain = Pending {
            pane,
            wait: ContinueTarget::Focus,
            items: items.into_iter(),
        };
        if self.advance(&mut chain) {
            self.pending.push(chain);
        }
    }

    fn advance(&mut self, chain: &mut Pending) -> bool {
        if let Err(e) = self.run_chain(chain) {
            self.push_error(chain.pane, &e);
            return false;
        }
        chain.items.len() != 0 && !self.should_quit
    }

    fn run_chain(&mut self, chain: &mut Pending) -> Result<(), DebuggerError> {
        while let Some(next) = chain.items.as_slice().first() {
            chain.wait = ContinueTarget::Focus;
            if self.debuggers[chain.pane].is_running()
                && matches!(
                    next,
                    ParsedItem::Run(
                        Command::Step { .. }
                            | Command::Node(_)
                            | Command::Continue {
                                target: ContinueTarget::Focus
                            }
                    )
                )
            {
                break;
            }
            match chain.items.next().unwrap() {
                ParsedItem::Display(text) => self.panes[chain.pane].push_ansi_block(&text),
                ParsedItem::Run(Command::Select { node }) => {
                    if node >= self.debuggers.len() {
                        return Err(DebuggerError::CommandParse(format!("no such node: {node}")));
                    }
                    self.focused = node;
                    chain.pane = node;
                }
                ParsedItem::Run(Command::Quit) => {
                    self.should_quit = true;
                    break;
                }
                ParsedItem::Run(Command::Stop) => stop_all(&self.debuggers),
                ParsedItem::Run(Command::Node(cmd)) => self.debuggers[chain.pane].execute(cmd)?,
                ParsedItem::Run(Command::Step { times }) => {
                    self.debuggers[chain.pane].start(Some(times))?;
                    break;
                }
                ParsedItem::Run(Command::Continue { target }) => {
                    match target {
                        ContinueTarget::Focus => self.debuggers[chain.pane].start(None)?,
                        ContinueTarget::All => start_all(&mut self.debuggers)?,
                    }
                    chain.wait = target;
                    break;
                }
            }
        }
        Ok(())
    }

    fn any_running(&self) -> bool {
        self.debuggers.iter().any(Debugger::is_running)
    }

    fn move_focus(&mut self, dir: FocusDir) {
        if self.panes.len() <= 1 {
            return;
        }
        if self.zoomed || self.last_pane_rects.len() <= 1 {
            let delta = match dir {
                FocusDir::Left | FocusDir::Up => -1,
                FocusDir::Right | FocusDir::Down => 1,
            };
            let len = self.panes.len() as isize;
            self.focused = (self.focused as isize + delta).rem_euclid(len) as usize;
            return;
        }
        if let Some(next) = find_neighbor(&self.last_pane_rects, self.focused, dir) {
            self.focused = next;
        }
    }

    fn push_error(&mut self, pane_idx: usize, err: &DebuggerError) {
        let mut text = format!("{err}");
        if err.style() == Some(ErrorStyle::Diagnostic) {
            let mut src: Option<&(dyn Error + 'static)> = err.source();
            while let Some(s) = src {
                text.push_str(&format!("\n  caused by: {s}"));
                src = s.source();
            }
            if let Some(bt) = err.backtrace() {
                text.push_str(&format!("\n\nStack backtrace:\n{bt}"));
            }
        }
        self.panes[pane_idx].push_ansi_block(&text);
    }

    pub(super) fn shutdown(&mut self) {
        stop_all(&self.debuggers);
    }
}

#[derive(Clone, Copy)]
enum FocusDir {
    Left,
    Right,
    Up,
    Down,
}

fn find_neighbor(rects: &[(usize, Rect)], focused: usize, dir: FocusDir) -> Option<usize> {
    let cur = rects.iter().find(|&&(idx, _)| idx == focused)?.1;
    let cur_cx = cur.x as i32 * 2 + cur.width as i32;
    let cur_cy = cur.y as i32 * 2 + cur.height as i32;

    let best_in = |filter: &dyn Fn(Rect) -> Option<(i32, i32, i32)>| -> Option<usize> {
        rects
            .iter()
            .filter(|&&(idx, _)| idx != focused)
            .filter_map(|&(idx, r)| filter(r).map(|key| (key, idx)))
            .min_by_key(|&(key, _)| key)
            .map(|(_, idx)| idx)
    };

    let overlap_x = |r: Rect| cur.x < r.x + r.width && r.x < cur.x + cur.width;
    let overlap_y = |r: Rect| cur.y < r.y + r.height && r.y < cur.y + cur.height;

    let direct = best_in(&|r| {
        let r_cx = r.x as i32 * 2 + r.width as i32;
        let r_cy = r.y as i32 * 2 + r.height as i32;
        match dir {
            FocusDir::Left if r.x + r.width <= cur.x => {
                let primary = (cur.x - (r.x + r.width)) as i32;
                let align = if overlap_y(r) { 0 } else { 1 };
                Some((align, primary, (cur_cy - r_cy).abs()))
            }
            FocusDir::Right if r.x >= cur.x + cur.width => {
                let primary = (r.x - (cur.x + cur.width)) as i32;
                let align = if overlap_y(r) { 0 } else { 1 };
                Some((align, primary, (cur_cy - r_cy).abs()))
            }
            FocusDir::Up if r.y + r.height <= cur.y => {
                let primary = (cur.y - (r.y + r.height)) as i32;
                let align = if overlap_x(r) { 0 } else { 1 };
                Some((align, primary, (cur_cx - r_cx).abs()))
            }
            FocusDir::Down if r.y >= cur.y + cur.height => {
                let primary = (r.y - (cur.y + cur.height)) as i32;
                let align = if overlap_x(r) { 0 } else { 1 };
                Some((align, primary, (cur_cx - r_cx).abs()))
            }
            _ => None,
        }
    });
    if direct.is_some() {
        return direct;
    }

    // Wrap along the same axis when already at the edge.
    best_in(&|r| {
        let r_cx = r.x as i32 * 2 + r.width as i32;
        let r_cy = r.y as i32 * 2 + r.height as i32;
        match dir {
            FocusDir::Left if r.x >= cur.x + cur.width => {
                let align = if overlap_y(r) { 0 } else { 1 };
                Some((align, -(r.x as i32), (cur_cy - r_cy).abs()))
            }
            FocusDir::Right if r.x + r.width <= cur.x => {
                let align = if overlap_y(r) { 0 } else { 1 };
                Some((align, r.x as i32, (cur_cy - r_cy).abs()))
            }
            FocusDir::Up if r.y >= cur.y + cur.height => {
                let align = if overlap_x(r) { 0 } else { 1 };
                Some((align, -(r.y as i32), (cur_cx - r_cx).abs()))
            }
            FocusDir::Down if r.y + r.height <= cur.y => {
                let align = if overlap_x(r) { 0 } else { 1 };
                Some((align, r.y as i32, (cur_cx - r_cx).abs()))
            }
            _ => None,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::interrupt::Interrupt;
    use remu_debugger::{CpuOption, RunState};

    fn two_nodes() -> TuiApp {
        let mut app =
            super::super::build_app(vec![CpuOption::default(); 2], &[], &Interrupt::new()).unwrap();
        for pane in 0..2 {
            app.dispatch_items(
                pane,
                parse_command_line("state bus write u32 0x80000000 0x6f").unwrap(),
            );
        }
        app
    }

    fn poll_until(app: &mut TuiApp, done: impl Fn(&TuiApp) -> bool) {
        use std::time::{Duration, Instant};

        let deadline = Instant::now() + Duration::from_secs(5);
        while !done(app) {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for node events"
            );
            app.poll_nodes();
            std::thread::yield_now();
        }
    }

    #[test]
    fn concurrent_steps_keep_uart_output_in_the_originating_pane() {
        let mut app = two_nodes();
        for (pane, &byte) in b"AB".iter().enumerate() {
            let addi = (u32::from(byte) << 20) | 0x313;
            let line = format!(
                "state bus write u32 0x80000000 0x100002b7 and \
                 state bus write u32 0x80000004 {addi} and \
                 state bus write u32 0x80000008 0x00628023 and step 3"
            );
            app.dispatch_items(pane, parse_command_line(&line).unwrap());
        }
        poll_until(&mut app, |app| !app.any_running());
        app.drain_messages();
        for (pane, expected) in app.panes.iter().zip(["A", "B"]) {
            let lines = pane.display_lines();
            assert_eq!(lines.len(), 1);
            assert_eq!(lines[0].to_string(), expected);
        }
    }

    #[test]
    fn chained_select_waits_for_the_previous_step_and_runs_both_nodes() {
        let mut app = two_nodes();
        app.dispatch_items(
            0,
            parse_command_line("step 10 and select 1 and step 20").unwrap(),
        );
        assert_eq!(app.focused, 0);
        assert!(app.debuggers[0].is_running());
        assert!(!app.debuggers[1].is_running());
        poll_until(&mut app, |app| !app.any_running());
        assert_eq!(app.focused, 1);
        assert!(app.pending.is_empty());
        for debugger in &app.debuggers {
            assert_eq!(debugger.state(), RunState::Halted(HaltReason::StepLimit));
        }
    }

    #[test]
    fn continue_all_waits_for_step_and_stop_interrupts_the_chain() {
        let mut app = two_nodes();
        app.dispatch_items(
            0,
            parse_command_line("step 3 and continue all and quit").unwrap(),
        );
        assert!(!app.debuggers[1].is_running());
        poll_until(&mut app, |app| app.debuggers[1].is_running());
        assert!(app.debuggers[0].is_running());
        app.dispatch_items(1, parse_command_line("stop").unwrap());
        poll_until(&mut app, |app| !app.any_running());
        assert!(app.pending.is_empty());
        assert!(!app.should_quit);
    }

    #[test]
    fn continue_all_resumes_the_chain_after_both_good_exits() {
        let mut app = two_nodes();
        // Write the successful exit code 0x5555 to the SiFive finisher.
        let program = "state bus write u32 0x80000000 0x001002b7 and \
                       state bus write u32 0x80000004 0x00005337 and \
                       state bus write u32 0x80000008 0x55530313 and \
                       state bus write u32 0x8000000c 0x0062a023";
        for pane in 0..2 {
            app.dispatch_items(pane, parse_command_line(program).unwrap());
        }
        app.dispatch_items(0, parse_command_line("continue all and select 1").unwrap());
        assert_eq!(app.focused, 0);
        poll_until(&mut app, |app| app.focused == 1);
        assert!(!app.any_running());
        for debugger in &app.debuggers {
            assert_eq!(debugger.state(), RunState::Exited(ExitCode::Good));
        }
    }

    #[test]
    fn a_running_pane_does_not_block_other_panes() {
        let mut app = two_nodes();
        app.dispatch_items(0, parse_command_line("continue").unwrap());
        app.dispatch_items(1, parse_command_line("step 1 and select 1").unwrap());
        poll_until(&mut app, |app| app.focused == 1);
        assert!(app.debuggers[0].is_running());
        app.dispatch_items(0, parse_command_line("quit").unwrap());
        assert!(app.should_quit);
        app.shutdown();
    }

    #[test]
    fn directional_focus_matches_vertical_horizontal_and_grid_layouts() {
        let vertical = vec![(0, Rect::new(0, 0, 60, 20)), (1, Rect::new(0, 20, 60, 20))];
        assert_eq!(find_neighbor(&vertical, 0, FocusDir::Down), Some(1));
        assert_eq!(find_neighbor(&vertical, 0, FocusDir::Up), Some(1));
        assert_eq!(find_neighbor(&vertical, 0, FocusDir::Left), None);
        assert_eq!(find_neighbor(&vertical, 0, FocusDir::Right), None);

        let horizontal = vec![(0, Rect::new(0, 0, 60, 40)), (1, Rect::new(60, 0, 60, 40))];
        assert_eq!(find_neighbor(&horizontal, 0, FocusDir::Right), Some(1));
        assert_eq!(find_neighbor(&horizontal, 0, FocusDir::Left), Some(1));
        assert_eq!(find_neighbor(&horizontal, 0, FocusDir::Up), None);
        assert_eq!(find_neighbor(&horizontal, 0, FocusDir::Down), None);

        let grid = vec![
            (0, Rect::new(0, 0, 60, 20)),
            (1, Rect::new(60, 0, 60, 20)),
            (2, Rect::new(0, 20, 60, 20)),
            (3, Rect::new(60, 20, 60, 20)),
        ];
        assert_eq!(find_neighbor(&grid, 0, FocusDir::Right), Some(1));
        assert_eq!(find_neighbor(&grid, 0, FocusDir::Down), Some(2));
        assert_eq!(find_neighbor(&grid, 3, FocusDir::Up), Some(1));
        assert_eq!(find_neighbor(&grid, 3, FocusDir::Left), Some(2));
    }
}
