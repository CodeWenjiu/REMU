use std::error::Error;
use std::io;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use remu_debugger::{
    Command, Console, ContinueTarget, Debugger, DebuggerError, DebuggerOption, ErrorStyle,
    ExitCode, HaltReason, ParsedItem, RunOutcome,
};
use remu_harness::NodeId;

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

pub(super) struct TuiApp {
    pub(super) debugger: Debugger,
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
        debugger: Debugger,
        msg_tx: Sender<(NodeId, PaneMsg)>,
        msg_rx: Receiver<(NodeId, PaneMsg)>,
        option: &DebuggerOption,
    ) -> Self {
        let tx_for_console = msg_tx.clone();
        let _ = debugger.set_console(move |id| Arc::new(TuiConsole::new(id, tx_for_console.clone())));

        let (graph, root) = remu_debugger::get_command_graph();
        let completer = RemuCompleter::new(graph.clone(), root);
        let highlighter = RemuHighlighter::new(graph, root);

        let cpus = option.simulator_option().cpus;
        let panes: Vec<PaneState> = cpus
            .iter()
            .enumerate()
            .map(|(i, cpu)| PaneState::new(NodeId(i), cpu.platform))
            .collect();

        let mut app = Self {
            debugger,
            panes,
            focused: 0,
            zoomed: false,
            last_pane_rects: Vec::new(),
            completer,
            highlighter,
            msg_rx,
            should_quit: false,
        };

        if !option.startup.is_empty() {
            app.run_startup(&option.startup);
        }

        app
    }

    fn run_startup(&mut self, startup: &[String]) {
        match self.debugger.parse_startup(startup) {
            Ok(items) => self.dispatch_items(self.focused, items),
            Err(e) => self.push_error(self.focused, &e),
        }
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
            let id = self.panes[idx].id;
            if let Some(result) = self.debugger.try_wait_node(id) {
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
                        false
                    }
                    Ok(RunOutcome::Stopped(HaltReason::Breakpoint(pc))) => {
                        self.panes[idx].push_status(
                            &format!("breakpoint at {pc:#010x}"),
                            Style::default().fg(Color::Yellow),
                        );
                        false
                    }
                    Ok(RunOutcome::Stopped(HaltReason::User)) => {
                        self.panes[idx]
                            .push_status("stopped", Style::default().fg(Color::Yellow));
                        false
                    }
                    Ok(RunOutcome::Stopped(HaltReason::StepLimit)) | Ok(RunOutcome::Done) => true,
                    Ok(RunOutcome::Stopped(HaltReason::Error)) => false,
                    Err(e) => {
                        self.push_error(idx, &e);
                        false
                    }
                };
                if continue_queue {
                    self.pump_queue(idx);
                } else {
                    self.panes[idx].pending_cmds.clear();
                }
            }
        }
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
                let focused_id = self.panes[self.focused].id;
                if self.debugger.is_node_running(focused_id) {
                    let _ = self.debugger.trip_stop_node(focused_id);
                } else if self.any_running() {
                    self.debugger.trip_stop_all();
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
                self.start_all_nodes();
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
            match self.debugger.parse_command_line(&line) {
                Ok(items) => self.dispatch_items(idx, items),
                Err(e) => self.push_error(idx, &e),
            }
        }
    }

    fn dispatch_items(&mut self, mut pane_idx: usize, items: Vec<ParsedItem>) {
        for item in items {
            match item {
                ParsedItem::Display(text) => {
                    self.panes[pane_idx].push_ansi_block(&text);
                }
                ParsedItem::Run(Command::Select { node }) => {
                    let id = NodeId(node);
                    if self.debugger.contains_node(id) {
                        self.focused = node;
                        pane_idx = node;
                    } else {
                        self.push_error(pane_idx, &DebuggerError::UnknownNode(id));
                        return;
                    }
                }
                ParsedItem::Run(Command::Quit) => {
                    self.should_quit = true;
                    return;
                }
                ParsedItem::Run(Command::Stop) => {
                    self.debugger.trip_stop_all();
                }
                ParsedItem::Run(Command::Continue {
                    target: ContinueTarget::All,
                }) => {
                    self.start_all_nodes();
                }
                ParsedItem::Run(cmd) => {
                    self.panes[pane_idx].pending_cmds.push_back(cmd);
                }
            }
        }
        self.pump_queue(pane_idx);
    }

    fn pump_queue(&mut self, pane_idx: usize) {
        let id = self.panes[pane_idx].id;
        while !self.debugger.is_node_running(id) {
            let Some(cmd) = self.panes[pane_idx].pending_cmds.pop_front() else {
                break;
            };
            match cmd {
                Command::Step { times } => {
                    if let Err(e) = self.debugger.start_node(id, Some(times)) {
                        self.push_error(pane_idx, &e);
                        self.panes[pane_idx].pending_cmds.clear();
                    }
                    break;
                }
                Command::Continue {
                    target: ContinueTarget::Focus,
                } => {
                    if let Err(e) = self.debugger.start_node(id, None) {
                        self.push_error(pane_idx, &e);
                        self.panes[pane_idx].pending_cmds.clear();
                    }
                    break;
                }
                Command::Continue {
                    target: ContinueTarget::All,
                } => {
                    self.start_all_nodes();
                    break;
                }
                Command::Stop => {
                    self.debugger.trip_stop_all();
                }
                Command::Select { node } => {
                    let target = NodeId(node);
                    if self.debugger.contains_node(target) {
                        self.focused = node;
                    } else {
                        self.push_error(pane_idx, &DebuggerError::UnknownNode(target));
                        self.panes[pane_idx].pending_cmds.clear();
                        break;
                    }
                }
                Command::Quit => {
                    self.should_quit = true;
                    self.panes[pane_idx].pending_cmds.clear();
                    break;
                }
                other => match self.debugger.exec_sync_on(id, other) {
                    Ok(()) => {}
                    Err(DebuggerError::ExitRequested) => {
                        self.should_quit = true;
                        self.panes[pane_idx].pending_cmds.clear();
                        break;
                    }
                    Err(e) => {
                        self.push_error(pane_idx, &e);
                        self.panes[pane_idx].pending_cmds.clear();
                        break;
                    }
                },
            }
        }
    }

    fn start_all_nodes(&mut self) {
        for idx in 0..self.panes.len() {
            let id = self.panes[idx].id;
            if self.debugger.is_node_running(id) {
                continue;
            }
            if let Err(e) = self.debugger.start_node(id, None) {
                self.push_error(idx, &e);
            }
        }
    }

    fn any_running(&self) -> bool {
        self.panes
            .iter()
            .any(|p| self.debugger.is_node_running(p.id))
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
        self.debugger.trip_stop_all();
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
