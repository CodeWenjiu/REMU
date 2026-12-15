use std::collections::VecDeque;

use ansi_to_tui::IntoText;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use remu_debugger::Command;
use remu_harness::NodeId;
use remu_types::Platform;

use super::input::InputEditor;

const MAX_LINES: usize = 10_000;

pub(super) struct PaneState {
    pub(super) id: NodeId,
    pub(super) platform: Platform,
    lines: VecDeque<Line<'static>>,
    uart_partial: Vec<u8>,
    pub(super) scroll_from_bottom: usize,
    pub(super) input: InputEditor,
    pub(super) pending_cmds: VecDeque<Command>,
}

impl PaneState {
    pub(super) fn new(id: NodeId, platform: Platform) -> Self {
        Self {
            id,
            platform,
            lines: VecDeque::new(),
            uart_partial: Vec::new(),
            scroll_from_bottom: 0,
            input: InputEditor::new(),
            pending_cmds: VecDeque::new(),
        }
    }

    pub(super) fn prompt(&self) -> String {
        format!("({})> ", self.platform.as_str())
    }

    pub(super) fn push_line(&mut self, line: Line<'static>) {
        self.lines.push_back(line);
        if self.lines.len() > MAX_LINES {
            self.lines.pop_front();
        }
    }

    pub(super) fn push_status(&mut self, text: &str, style: Style) {
        self.flush_uart_partial();
        for part in text.split('\n') {
            self.push_line(Line::from(Span::styled(part.to_string(), style)));
        }
    }

    pub(super) fn push_command_echo(&mut self, cmd: &str) {
        self.flush_uart_partial();
        let prompt_text = self.prompt();
        let pad = " ".repeat(prompt_text.chars().count());
        let prompt = Span::styled(
            prompt_text,
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        );
        let mut first = true;
        for part in cmd.split('\n') {
            if first {
                self.push_line(Line::from(vec![
                    prompt.clone(),
                    Span::styled(part.to_string(), Style::default().fg(Color::White)),
                ]));
                first = false;
            } else {
                self.push_line(Line::from(vec![
                    Span::raw(pad.clone()),
                    Span::styled(part.to_string(), Style::default().fg(Color::White)),
                ]));
            }
        }
    }

    pub(super) fn push_ansi_block(&mut self, text: &str) {
        self.flush_uart_partial();
        for line in ansi_to_owned_lines(text.as_bytes()) {
            self.push_line(line);
        }
    }

    pub(super) fn push_uart_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            match b {
                b'\n' => {
                    if self.uart_partial.last() == Some(&b'\r') {
                        self.uart_partial.pop();
                    }
                    let owned = ansi_to_owned_lines(&self.uart_partial);
                    self.uart_partial.clear();
                    if owned.is_empty() {
                        self.push_line(Line::default());
                    } else {
                        for line in owned {
                            self.push_line(line);
                        }
                    }
                }
                b'\r' => {
                    // Keep `\r` only as a marker; a trailing `\n` strips it, while
                    // subsequent non-`\n` bytes overwrite the current line.
                    if self.uart_partial.last() != Some(&b'\r') {
                        self.uart_partial.push(b'\r');
                    }
                }
                other => {
                    if self.uart_partial.last() == Some(&b'\r') {
                        self.uart_partial.clear();
                    }
                    self.uart_partial.push(other);
                }
            }
        }
    }

    fn flush_uart_partial(&mut self) {
        if self.uart_partial.is_empty() {
            return;
        }
        if self.uart_partial.last() == Some(&b'\r') {
            self.uart_partial.pop();
        }
        let owned = ansi_to_owned_lines(&self.uart_partial);
        self.uart_partial.clear();
        for line in owned {
            self.push_line(line);
        }
    }

    pub(super) fn display_lines(&self) -> Vec<Line<'static>> {
        let mut out: Vec<Line<'static>> = self.lines.iter().cloned().collect();
        if !self.uart_partial.is_empty() {
            let trimmed = self
                .uart_partial
                .strip_suffix(b"\r")
                .unwrap_or(&self.uart_partial);
            let mut partial = ansi_to_owned_lines(trimmed);
            if partial.is_empty() {
                out.push(Line::default());
            } else {
                out.append(&mut partial);
            }
        }
        out
    }

    pub(super) fn scroll_up(&mut self, delta: usize) {
        let max_scroll = self.lines.len();
        self.scroll_from_bottom = self.scroll_from_bottom.saturating_add(delta).min(max_scroll);
    }

    pub(super) fn scroll_down(&mut self, delta: usize) {
        self.scroll_from_bottom = self.scroll_from_bottom.saturating_sub(delta);
    }

    pub(super) fn scroll_to_bottom(&mut self) {
        self.scroll_from_bottom = 0;
    }
}

pub(super) fn ansi_to_owned_lines(bytes: &[u8]) -> Vec<Line<'static>> {
    match bytes.into_text() {
        Ok(text) => text
            .lines
            .into_iter()
            .map(|line| {
                let spans: Vec<Span<'static>> = line
                    .spans
                    .into_iter()
                    .map(|span| Span::styled(span.content.into_owned(), span.style))
                    .collect();
                Line::from(spans).style(line.style)
            })
            .collect(),
        Err(_) => {
            let lossy = String::from_utf8_lossy(bytes);
            lossy
                .split('\n')
                .map(|s| Line::from(s.to_string()))
                .collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uart_accumulates_lines_and_handles_crlf() {
        let mut pane = PaneState::new(NodeId(0), Platform::Remu);
        pane.push_uart_bytes(b"hello ");
        assert_eq!(pane.display_lines().len(), 1);
        pane.push_uart_bytes(b"world\r\nnext");
        let lines = pane.display_lines();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].to_string(), "hello world");
        assert_eq!(lines[1].to_string(), "next");
    }

    #[test]
    fn uart_carriage_return_overwrites_current_line() {
        let mut pane = PaneState::new(NodeId(0), Platform::Remu);
        pane.push_uart_bytes(b"old\rnew\n");
        let lines = pane.display_lines();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].to_string(), "new");
    }

    #[test]
    fn prompt_shows_platform() {
        assert_eq!(PaneState::new(NodeId(0), Platform::Remu).prompt(), "(remu)> ");
        assert_eq!(PaneState::new(NodeId(1), Platform::Nzea).prompt(), "(nzea)> ");
    }
}
