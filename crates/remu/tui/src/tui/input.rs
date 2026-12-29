use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::completer::{RemuCompleter, Suggestion};
use super::validator;

const MAX_HISTORY: usize = 300;
const HISTORY_PATH: &str = "target/cli-history.txt";
const HISTORY_NEWLINE_MARKER: &str = "<newline>";

#[derive(Clone, Debug)]
pub(super) struct CompletionMenu {
    base_buf: String,
    pub(super) suggestions: Vec<Suggestion>,
    pub(super) selected: usize,
}

pub(super) enum InputAction {
    None,
    Submit(String),
}

pub(super) struct InputEditor {
    buf: String,
    cursor: usize,
    history: Vec<String>,
    history_idx: Option<usize>,
    draft: String,
    completion: Option<CompletionMenu>,
    history_file: Option<PathBuf>,
}

impl InputEditor {
    pub(super) fn new() -> Self {
        let path = PathBuf::from(HISTORY_PATH);
        let history = load_history(&path);
        Self {
            buf: String::new(),
            cursor: 0,
            history,
            history_idx: None,
            draft: String::new(),
            completion: None,
            history_file: Some(path),
        }
    }

    #[cfg(test)]
    fn in_memory() -> Self {
        Self {
            buf: String::new(),
            cursor: 0,
            history: Vec::new(),
            history_idx: None,
            draft: String::new(),
            completion: None,
            history_file: None,
        }
    }

    pub(super) fn text(&self) -> &str {
        &self.buf
    }

    pub(super) fn cursor(&self) -> usize {
        self.cursor
    }

    pub(super) fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub(super) fn completion_menu(&self) -> Option<&CompletionMenu> {
        self.completion.as_ref()
    }

    pub(super) fn clear(&mut self) {
        self.buf.clear();
        self.cursor = 0;
        self.history_idx = None;
        self.draft.clear();
        self.completion = None;
    }

    pub(super) fn hint(&self, completer: &RemuCompleter) -> Option<String> {
        if self.completion.is_some() || self.buf.is_empty() || self.cursor != self.buf.len() {
            return None;
        }
        if let Some(entry) = self
            .history
            .iter()
            .rev()
            .find(|h| h.len() > self.buf.len() && h.starts_with(&self.buf))
        {
            return Some(entry[self.buf.len()..].to_string());
        }
        let suggestions = completer.complete(&self.buf, self.cursor);
        let first = suggestions.first()?;
        if first.span.end != self.buf.len() || first.span.start > self.buf.len() {
            return None;
        }
        let typed = &self.buf[first.span.start..first.span.end];
        first
            .value
            .strip_prefix(typed)
            .filter(|suffix| !suffix.is_empty())
            .map(str::to_string)
    }

    pub(super) fn handle_key(&mut self, key: KeyEvent, completer: &RemuCompleter) -> InputAction {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);

        match key.code {
            KeyCode::Tab => {
                self.trigger_completion(completer, false);
                InputAction::None
            }
            KeyCode::BackTab => {
                self.trigger_completion(completer, true);
                InputAction::None
            }
            KeyCode::Enter if ctrl && alt => {
                self.completion = None;
                self.history_idx = None;
                self.insert_char('\n');
                InputAction::None
            }
            KeyCode::Enter => {
                if self.completion.take().is_some() {
                    return InputAction::None;
                }
                if validator::is_incomplete(&self.buf) {
                    self.insert_char('\n');
                    return InputAction::None;
                }
                let submitted = if self.buf.trim().is_empty() {
                    self.history.last().cloned().unwrap_or_default()
                } else {
                    let line = self.buf.clone();
                    self.record_history(&line);
                    line
                };
                self.clear();
                if submitted.trim().is_empty() {
                    InputAction::None
                } else {
                    InputAction::Submit(submitted)
                }
            }
            KeyCode::Backspace => {
                self.completion = None;
                self.history_idx = None;
                if self.cursor > 0 {
                    let prev = prev_char_boundary(&self.buf, self.cursor);
                    self.buf.drain(prev..self.cursor);
                    self.cursor = prev;
                }
                InputAction::None
            }
            KeyCode::Delete => {
                self.completion = None;
                self.history_idx = None;
                if self.cursor < self.buf.len() {
                    let next = next_char_boundary(&self.buf, self.cursor);
                    self.buf.drain(self.cursor..next);
                }
                InputAction::None
            }
            KeyCode::Left if ctrl && !alt => {
                self.completion = None;
                self.cursor = prev_word_boundary(&self.buf, self.cursor);
                InputAction::None
            }
            KeyCode::Right if ctrl && !alt => {
                self.completion = None;
                self.cursor = next_word_boundary(&self.buf, self.cursor);
                InputAction::None
            }
            KeyCode::Left if !alt => {
                self.completion = None;
                if self.cursor > 0 {
                    self.cursor = prev_char_boundary(&self.buf, self.cursor);
                }
                InputAction::None
            }
            KeyCode::Right if !alt => {
                self.completion = None;
                if self.cursor < self.buf.len() {
                    self.cursor = next_char_boundary(&self.buf, self.cursor);
                } else if let Some(suffix) = self.hint(completer) {
                    self.buf.push_str(&suffix);
                    self.cursor = self.buf.len();
                }
                InputAction::None
            }
            KeyCode::Home => {
                self.completion = None;
                self.cursor = line_start(&self.buf, self.cursor);
                InputAction::None
            }
            KeyCode::End => {
                self.completion = None;
                self.cursor = line_end(&self.buf, self.cursor);
                InputAction::None
            }
            KeyCode::Up if !shift && !ctrl && !alt => {
                self.completion = None;
                if !self.move_cursor_up() {
                    self.history_prev();
                }
                InputAction::None
            }
            KeyCode::Down if !shift && !ctrl && !alt => {
                self.completion = None;
                if !self.move_cursor_down() {
                    self.history_next();
                }
                InputAction::None
            }
            KeyCode::Char(c) if !ctrl && !alt => {
                self.completion = None;
                self.history_idx = None;
                self.insert_char(c);
                InputAction::None
            }
            _ => InputAction::None,
        }
    }

    fn insert_char(&mut self, c: char) {
        self.buf.insert(self.cursor, c);
        self.cursor += c.len_utf8();
    }

    fn move_cursor_up(&mut self) -> bool {
        let cur_start = line_start(&self.buf, self.cursor);
        if cur_start == 0 {
            return false;
        }
        let col = self.buf[cur_start..self.cursor].chars().count();
        let prev_end = cur_start - 1;
        let prev_start = line_start(&self.buf, prev_end);
        self.cursor = byte_at_char_col(&self.buf[prev_start..prev_end], col) + prev_start;
        true
    }

    fn move_cursor_down(&mut self) -> bool {
        let cur_end = line_end(&self.buf, self.cursor);
        if cur_end >= self.buf.len() {
            return false;
        }
        let cur_start = line_start(&self.buf, self.cursor);
        let col = self.buf[cur_start..self.cursor].chars().count();
        let next_start = cur_end + 1;
        let next_end = line_end(&self.buf, next_start);
        self.cursor = byte_at_char_col(&self.buf[next_start..next_end], col) + next_start;
        true
    }

    fn history_prev(&mut self) {
        if self.history.is_empty() {
            return;
        }
        let next_idx = match self.history_idx {
            None => {
                self.draft = self.buf.clone();
                self.history.len() - 1
            }
            Some(0) => 0,
            Some(i) => i - 1,
        };
        self.history_idx = Some(next_idx);
        self.buf = self.history[next_idx].clone();
        self.cursor = self.buf.len();
    }

    fn history_next(&mut self) {
        let Some(idx) = self.history_idx else {
            return;
        };
        if idx + 1 >= self.history.len() {
            self.history_idx = None;
            self.buf = std::mem::take(&mut self.draft);
        } else {
            let next = idx + 1;
            self.history_idx = Some(next);
            self.buf = self.history[next].clone();
        }
        self.cursor = self.buf.len();
    }

    fn trigger_completion(&mut self, completer: &RemuCompleter, reverse: bool) {
        if let Some(menu) = &mut self.completion {
            if menu.suggestions.is_empty() {
                self.completion = None;
                return;
            }
            let len = menu.suggestions.len();
            menu.selected = if reverse {
                (menu.selected + len - 1) % len
            } else {
                (menu.selected + 1) % len
            };
            let base_buf = menu.base_buf.clone();
            let suggestion = menu.suggestions[menu.selected].clone();
            self.apply_suggestion(&base_buf, &suggestion);
            return;
        }

        let suggestions = completer.complete(&self.buf, self.cursor);
        if suggestions.is_empty() {
            return;
        }
        let base_buf = self.buf.clone();
        if suggestions.len() == 1 {
            self.apply_suggestion(&base_buf, &suggestions[0]);
            return;
        }
        let selected = if reverse { suggestions.len() - 1 } else { 0 };
        let first = suggestions[selected].clone();
        self.completion = Some(CompletionMenu {
            base_buf: base_buf.clone(),
            suggestions,
            selected,
        });
        self.apply_suggestion(&base_buf, &first);
    }

    fn apply_suggestion(&mut self, base: &str, suggestion: &Suggestion) {
        let start = suggestion.span.start.min(base.len());
        let end = suggestion.span.end.min(base.len());
        let mut out = String::with_capacity(base.len() + suggestion.value.len() + 1);
        out.push_str(&base[..start]);
        out.push_str(&suggestion.value);
        if suggestion.append_whitespace && !base[end..].starts_with(char::is_whitespace) {
            out.push(' ');
        }
        let new_cursor = out.len();
        out.push_str(&base[end..]);
        self.buf = out;
        self.cursor = new_cursor;
    }

    fn record_history(&mut self, line: &str) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.history.last().map(String::as_str) == Some(trimmed) {
            return;
        }
        self.history.push(trimmed.to_string());
        if self.history.len() > MAX_HISTORY {
            let excess = self.history.len() - MAX_HISTORY;
            self.history.drain(..excess);
        }
        if let Some(path) = &self.history_file {
            let encoded = encode_history_entry(trimmed);
            append_history(path, &encoded);
        }
    }
}

fn encode_history_entry(entry: &str) -> String {
    entry.replace('\n', HISTORY_NEWLINE_MARKER)
}

fn decode_history_entry(raw: &str) -> String {
    raw.trim().replace(HISTORY_NEWLINE_MARKER, "\n")
}

fn line_start(s: &str, idx: usize) -> usize {
    s[..idx].rfind('\n').map_or(0, |pos| pos + 1)
}

fn line_end(s: &str, idx: usize) -> usize {
    s[idx..].find('\n').map_or(s.len(), |rel| idx + rel)
}

fn byte_at_char_col(line: &str, target_col: usize) -> usize {
    line.char_indices()
        .nth(target_col)
        .map_or(line.len(), |(pos, _)| pos)
}

fn prev_char_boundary(s: &str, idx: usize) -> usize {
    s[..idx]
        .char_indices()
        .next_back()
        .map_or(0, |(pos, _)| pos)
}

fn next_char_boundary(s: &str, idx: usize) -> usize {
    s[idx..]
        .chars()
        .next()
        .map_or(s.len(), |c| idx + c.len_utf8())
}

fn prev_word_boundary(s: &str, mut idx: usize) -> usize {
    while idx > 0 {
        let prev = prev_char_boundary(s, idx);
        if s[prev..idx].chars().all(char::is_whitespace) {
            idx = prev;
        } else {
            break;
        }
    }
    while idx > 0 {
        let prev = prev_char_boundary(s, idx);
        if s[prev..idx].chars().all(char::is_whitespace) {
            break;
        }
        idx = prev;
    }
    idx
}

fn next_word_boundary(s: &str, mut idx: usize) -> usize {
    let len = s.len();
    while idx < len {
        let next = next_char_boundary(s, idx);
        if s[idx..next].chars().all(char::is_whitespace) {
            idx = next;
        } else {
            break;
        }
    }
    while idx < len {
        let next = next_char_boundary(s, idx);
        if s[idx..next].chars().all(char::is_whitespace) {
            break;
        }
        idx = next;
    }
    idx
}

fn load_history(path: &PathBuf) -> Vec<String> {
    let Ok(content) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut lines: Vec<String> = content
        .lines()
        .map(decode_history_entry)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() > MAX_HISTORY {
        lines.drain(..lines.len() - MAX_HISTORY);
    }
    lines
}

fn append_history(path: &PathBuf, entry: &str) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{entry}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn ctrl_key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::CONTROL)
    }

    fn completer() -> RemuCompleter {
        let (graph, root) = crate::flow::command::get_command_graph();
        RemuCompleter::new(graph, root)
    }

    #[test]
    fn edits_and_repeats_last_command_on_empty_enter() {
        let c = completer();
        let mut ed = InputEditor::in_memory();
        for ch in "step 5".chars() {
            ed.handle_key(key(KeyCode::Char(ch)), &c);
        }
        assert!(matches!(
            ed.handle_key(key(KeyCode::Enter), &c),
            InputAction::Submit(ref s) if s == "step 5"
        ));
        assert!(matches!(
            ed.handle_key(key(KeyCode::Enter), &c),
            InputAction::Submit(ref s) if s == "step 5"
        ));
    }

    #[test]
    fn unclosed_brace_inserts_newline_until_closed() {
        let c = completer();
        let mut ed = InputEditor::in_memory();
        for ch in "{ step 1".chars() {
            ed.handle_key(key(KeyCode::Char(ch)), &c);
        }
        assert!(matches!(
            ed.handle_key(key(KeyCode::Enter), &c),
            InputAction::None
        ));
        assert_eq!(ed.text(), "{ step 1\n");

        ed.handle_key(key(KeyCode::Char('}')), &c);
        assert!(matches!(
            ed.handle_key(key(KeyCode::Enter), &c),
            InputAction::Submit(ref s) if s == "{ step 1\n}"
        ));
    }

    #[test]
    fn tab_completes_command_and_right_accepts_hint() {
        let c = completer();
        let mut ed = InputEditor::in_memory();
        for ch in "cont".chars() {
            ed.handle_key(key(KeyCode::Char(ch)), &c);
        }
        assert_eq!(ed.hint(&c).as_deref(), Some("inue"));
        ed.handle_key(key(KeyCode::Right), &c);
        assert_eq!(ed.text(), "continue");

        ed.clear();
        for ch in "cont".chars() {
            ed.handle_key(key(KeyCode::Char(ch)), &c);
        }
        ed.handle_key(key(KeyCode::Tab), &c);
        assert_eq!(ed.text(), "continue ");
    }

    #[test]
    fn ctrl_arrows_move_by_word() {
        let c = completer();
        let mut ed = InputEditor::in_memory();
        for ch in "state reg pc".chars() {
            ed.handle_key(key(KeyCode::Char(ch)), &c);
        }
        ed.handle_key(ctrl_key(KeyCode::Left), &c);
        assert_eq!(ed.cursor(), 10);
        ed.handle_key(ctrl_key(KeyCode::Left), &c);
        assert_eq!(ed.cursor(), 6);
        ed.handle_key(ctrl_key(KeyCode::Right), &c);
        assert_eq!(ed.cursor(), 9);
    }

    #[test]
    fn ctrl_alt_enter_inserts_newline_anywhere() {
        let c = completer();
        let mut ed = InputEditor::in_memory();
        for ch in "step 10".chars() {
            ed.handle_key(key(KeyCode::Char(ch)), &c);
        }
        ed.handle_key(ctrl_key(KeyCode::Left), &c);
        let ctrl_alt_enter =
            KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL | KeyModifiers::ALT);
        assert!(matches!(
            ed.handle_key(ctrl_alt_enter, &c),
            InputAction::None
        ));
        assert_eq!(ed.text(), "step \n10");
        assert_eq!(ed.cursor(), 6);
    }

    #[test]
    fn multiline_up_down_home_end_move_within_buffer() {
        let c = completer();
        let mut ed = InputEditor::in_memory();
        for ch in "{\n  step 1\n}".chars() {
            ed.handle_key(key(KeyCode::Char(ch)), &c);
        }
        // Cursor at end of line 3 (`}`): Up goes to line 2 col 1, Home/End stay on line 2.
        ed.handle_key(key(KeyCode::Up), &c);
        assert_eq!(ed.cursor(), 3);
        ed.handle_key(key(KeyCode::End), &c);
        assert_eq!(ed.cursor(), 10);
        ed.handle_key(key(KeyCode::Home), &c);
        assert_eq!(ed.cursor(), 2);
        ed.handle_key(key(KeyCode::Down), &c);
        assert_eq!(ed.cursor(), 11);
    }

    #[test]
    fn multiline_history_roundtrips_and_hints_preserve_newlines() {
        let cmd = "{\n  state bus mem-map\n} and {\n  state reg pc read\n}";
        assert_eq!(decode_history_entry(&encode_history_entry(cmd)), cmd);

        let c = completer();
        let mut ed = InputEditor::in_memory();
        ed.record_history(cmd);

        ed.handle_key(key(KeyCode::Char('{')), &c);
        assert_eq!(ed.hint(&c).as_deref(), Some(&cmd[1..]));
        ed.handle_key(key(KeyCode::Right), &c);
        assert_eq!(ed.text(), cmd);
    }
}
