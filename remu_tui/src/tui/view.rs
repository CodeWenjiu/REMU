use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};
use remu_debugger::DebuggerNodeState as NodeState;

use super::app::TuiApp;
use super::completer::RemuCompleter;
use super::highlighter::RemuHighlighter;
use super::input::CompletionMenu;
use super::pane::PaneState;

fn choose_grid(area: Rect, count: usize) -> (usize, usize) {
    let w = area.width as f64;
    let h = (area.height as f64) * 2.0;
    if count <= 1 || w <= 0.0 || h <= 0.0 {
        return (1, count.max(1));
    }
    if count == 2 {
        return if w >= h { (2, 1) } else { (1, 2) };
    }
    let target_ratio = w / h;
    let mut best = (1usize, count);
    let mut best_score = f64::INFINITY;
    for cols in 1..=count {
        let rows = count.div_ceil(cols);
        let grid_ratio = (cols as f64) / (rows as f64);
        let ratio_err = (grid_ratio / target_ratio).ln().abs();
        let empty_penalty = ((cols * rows - count) as f64) * 0.15;
        let score = ratio_err + empty_penalty;
        if score < best_score {
            best_score = score;
            best = (cols, rows);
        }
    }
    best
}

pub(super) fn compute_pane_rects(
    area: Rect,
    count: usize,
    focused: usize,
    zoomed: bool,
) -> Vec<(usize, Rect)> {
    if count == 0 || area.width == 0 || area.height == 0 {
        return Vec::new();
    }
    if zoomed || count == 1 {
        return vec![(focused.min(count - 1), area)];
    }

    let (cols, rows) = choose_grid(area, count);
    let row_constraints: Vec<Constraint> = (0..rows)
        .map(|_| Constraint::Ratio(1, rows as u32))
        .collect();
    let row_rects = Layout::default()
        .direction(Direction::Vertical)
        .constraints(row_constraints)
        .split(area);

    let mut out = Vec::with_capacity(count);
    let mut idx = 0usize;
    for row_rect in row_rects.iter() {
        let remaining = count - idx;
        let row_cols = remaining.min(cols);
        let col_constraints: Vec<Constraint> = (0..row_cols)
            .map(|_| Constraint::Ratio(1, row_cols as u32))
            .collect();
        let col_rects = Layout::default()
            .direction(Direction::Horizontal)
            .constraints(col_constraints)
            .split(*row_rect);
        for col_rect in col_rects.iter() {
            out.push((idx, *col_rect));
            idx += 1;
        }
    }
    out
}

pub(super) fn draw(frame: &mut Frame<'_>, app: &mut TuiApp) {
    let area = frame.area();
    let rects = compute_pane_rects(area, app.panes.len(), app.focused, app.zoomed);
    app.last_pane_rects = rects.clone();

    for (idx, rect) in rects {
        let is_focused = idx == app.focused;
        let has_left_divider = rect.x > area.x;
        let is_running = app.debugger.is_node_running(app.panes[idx].id);
        let state = if is_running {
            NodeState::Running
        } else {
            app.debugger
                .node_state(app.panes[idx].id)
                .unwrap_or(NodeState::Idle)
        };
        draw_pane(
            frame,
            rect,
            &app.panes[idx],
            state,
            is_focused,
            has_left_divider,
            app.zoomed && app.panes.len() > 1,
            &app.completer,
            &app.highlighter,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_pane(
    frame: &mut Frame<'_>,
    area: Rect,
    pane: &PaneState,
    state: NodeState,
    is_focused: bool,
    has_left_divider: bool,
    is_zoomed: bool,
    completer: &RemuCompleter,
    highlighter: &RemuHighlighter,
) {
    if area.height < 2 || area.width < 4 {
        return;
    }

    let content_area = if has_left_divider && area.width > 4 {
        let divider = Block::default()
            .borders(Borders::LEFT)
            .border_style(Style::default().fg(Color::DarkGray));
        let inner = divider.inner(area);
        frame.render_widget(divider, area);
        inner
    } else {
        area
    };

    let header_area = Rect {
        x: content_area.x,
        y: content_area.y,
        width: content_area.width,
        height: 1,
    };
    let body_area = Rect {
        x: content_area.x,
        y: content_area.y + 1,
        width: content_area.width,
        height: content_area.height - 1,
    };

    draw_pane_header(frame, header_area, pane, state, is_focused, is_zoomed);

    let input_layout = build_input_layout(
        pane,
        body_area.width,
        is_focused,
        completer,
        highlighter,
    );
    let input_h = (input_layout.lines.len().max(1) as u16).min(body_area.height.max(1));
    let max_output_h = body_area.height.saturating_sub(input_h);

    let display_lines = pane.display_lines();
    let total_output_rows = if display_lines.is_empty() {
        0
    } else {
        wrapped_line_count(&display_lines, body_area.width)
    };
    let used_output_h = if pane.scroll_from_bottom > 0 {
        max_output_h
    } else {
        (total_output_rows as u16).min(max_output_h)
    };

    let output_area = Rect {
        x: body_area.x,
        y: body_area.y,
        width: body_area.width,
        height: used_output_h,
    };
    let input_area = Rect {
        x: body_area.x,
        y: body_area.y + used_output_h,
        width: body_area.width,
        height: input_h,
    };
    let below_area = Rect {
        x: body_area.x,
        y: input_area.y + input_area.height,
        width: body_area.width,
        height: body_area.height.saturating_sub(used_output_h + input_h),
    };

    if output_area.height > 0 {
        let paragraph = Paragraph::new(Text::from(display_lines)).wrap(Wrap { trim: false });
        let visible_rows = output_area.height as usize;
        let max_scroll = total_output_rows.saturating_sub(visible_rows);
        let scroll_y = max_scroll
            .saturating_sub(pane.scroll_from_bottom)
            .min(u16::MAX as usize) as u16;
        frame.render_widget(paragraph.scroll((scroll_y, 0)), output_area);
    }

    draw_input(frame, input_area, input_layout, is_focused);

    if is_focused
        && let Some(menu) = pane.input.completion_menu()
    {
        if below_area.height >= 3 {
            draw_completion_popup(frame, below_area, menu, false);
        } else {
            draw_completion_popup(frame, output_area, menu, true);
        }
    }
}

fn draw_pane_header(
    frame: &mut Frame<'_>,
    area: Rect,
    pane: &PaneState,
    state: NodeState,
    is_focused: bool,
    is_zoomed: bool,
) {
    let (state_label, state_color) = match state {
        NodeState::Idle => ("IDLE", Color::DarkGray),
        NodeState::Running => ("RUNNING", Color::Green),
        NodeState::Halted => ("HALTED", Color::Yellow),
        NodeState::Exited => ("EXITED", Color::Magenta),
    };

    let bar_bg = if is_focused {
        Color::Rgb(28, 36, 48)
    } else {
        Color::Rgb(18, 20, 24)
    };
    let bar_style = Style::default().bg(bar_bg);

    let node_span = if is_focused {
        Span::styled(
            format!(" node {} ", pane.id),
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )
    } else {
        Span::styled(
            format!(" node {} ", pane.id),
            Style::default().fg(Color::DarkGray).bg(bar_bg),
        )
    };

    let state_span = Span::styled(
        format!(" [{state_label}]"),
        Style::default()
            .fg(if is_focused { state_color } else { Color::DarkGray })
            .bg(bar_bg)
            .add_modifier(if is_focused {
                Modifier::BOLD
            } else {
                Modifier::empty()
            }),
    );

    let mut spans = vec![node_span, state_span];
    if pane.scroll_from_bottom > 0 {
        spans.push(Span::styled(
            format!(" [+{}↑]", pane.scroll_from_bottom),
            Style::default().fg(Color::Yellow).bg(bar_bg),
        ));
    }
    if is_zoomed {
        spans.push(Span::styled(
            " [ZOOM]",
            Style::default()
                .fg(Color::Cyan)
                .bg(bar_bg)
                .add_modifier(Modifier::BOLD),
        ));
    }

    frame.render_widget(Paragraph::new(Line::from(spans)).style(bar_style), area);
}

fn wrapped_line_count(lines: &[Line<'_>], width: u16) -> usize {
    let w = (width as usize).max(1);
    lines.iter().map(|line| line.width().max(1).div_ceil(w)).sum()
}

struct InputLayout {
    lines: Vec<Line<'static>>,
    cursor_row: usize,
    cursor_col: usize,
}

fn build_input_layout(
    pane: &PaneState,
    width: u16,
    is_focused: bool,
    completer: &RemuCompleter,
    highlighter: &RemuHighlighter,
) -> InputLayout {
    let w = (width as usize).max(1);
    let text = pane.input.text();
    let cursor = pane.input.cursor().min(text.len());
    let prompt_style = if is_focused {
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::DarkGray)
    };

    let prompt_str = pane.prompt();
    let prompt_chars = prompt_str.chars().count();
    let cont_prefix = " ".repeat(prompt_chars);

    let highlighted = highlighter.highlight(text);
    let mut logical: Vec<Vec<(Style, String)>> = vec![vec![(prompt_style, prompt_str)]];

    for (style, segment) in highlighted {
        let mut first = true;
        for part in segment.split('\n') {
            if !first {
                logical.push(vec![(Style::default(), cont_prefix.clone())]);
            }
            if !part.is_empty() {
                logical.last_mut().unwrap().push((style, part.to_string()));
            }
            first = false;
        }
    }

    if is_focused
        && let Some(hint) = pane.input.hint(completer)
    {
        let hint_style = Style::default()
            .fg(Color::DarkGray)
            .add_modifier(Modifier::ITALIC);
        let mut first = true;
        for part in hint.split('\n') {
            if !first {
                logical.push(vec![(Style::default(), cont_prefix.clone())]);
            }
            if !part.is_empty() {
                logical.last_mut().unwrap().push((hint_style, part.to_string()));
            }
            first = false;
        }
    }

    let before_cursor = &text[..cursor];
    let target_logical_row = before_cursor.bytes().filter(|&b| b == b'\n').count();
    let cur_line_start = before_cursor.rfind('\n').map_or(0, |idx| idx + 1);
    let target_logical_col = before_cursor[cur_line_start..].chars().count() + prompt_chars;

    let mut visual_lines: Vec<Line<'static>> = Vec::new();
    let mut cursor_row = 0usize;
    let mut cursor_col = 0usize;

    for (row_idx, segments) in logical.into_iter().enumerate() {
        let base_visual_row = visual_lines.len();
        let mut cur_spans: Vec<Span<'static>> = Vec::new();
        let mut col = 0usize;

        for (style, seg) in segments {
            let mut chunk = String::new();
            for ch in seg.chars() {
                if col == w {
                    if !chunk.is_empty() {
                        cur_spans.push(Span::styled(std::mem::take(&mut chunk), style));
                    }
                    visual_lines.push(Line::from(std::mem::take(&mut cur_spans)));
                    col = 0;
                }
                chunk.push(ch);
                col += 1;
            }
            if !chunk.is_empty() {
                cur_spans.push(Span::styled(chunk, style));
            }
        }
        visual_lines.push(Line::from(cur_spans));

        if row_idx == target_logical_row {
            cursor_row = base_visual_row + (target_logical_col / w);
            cursor_col = target_logical_col % w;
            if cursor_row >= visual_lines.len() {
                visual_lines.push(Line::default());
            }
        }
    }

    InputLayout {
        lines: visual_lines,
        cursor_row,
        cursor_col,
    }
}

fn draw_input(frame: &mut Frame<'_>, area: Rect, layout: InputLayout, is_focused: bool) {
    let visible_h = area.height as usize;
    let scroll_v = layout.cursor_row.saturating_sub(visible_h.saturating_sub(1));

    frame.render_widget(
        Paragraph::new(Text::from(layout.lines)).scroll((scroll_v as u16, 0)),
        area,
    );

    if is_focused {
        let cx = area.x + layout.cursor_col.min(area.width.saturating_sub(1) as usize) as u16;
        let cy = area.y
            + layout
                .cursor_row
                .saturating_sub(scroll_v)
                .min(area.height.saturating_sub(1) as usize) as u16;
        frame.set_cursor_position((cx, cy));
    }
}

fn draw_completion_popup(
    frame: &mut Frame<'_>,
    host_area: Rect,
    menu: &CompletionMenu,
    anchor_bottom: bool,
) {
    if host_area.height < 3 || host_area.width < 12 || menu.suggestions.is_empty() {
        return;
    }

    let max_item_len = menu
        .suggestions
        .iter()
        .map(|s| s.value.chars().count())
        .max()
        .unwrap_or(4);
    let col_width = (max_item_len + 3).max(8);
    let inner_w = host_area.width.saturating_sub(2) as usize;
    let cols = (inner_w / col_width).clamp(1, 6);
    let total_rows = menu.suggestions.len().div_ceil(cols);
    let max_rows = (host_area.height.saturating_sub(2) as usize).clamp(1, 6);
    let shown_rows = total_rows.min(max_rows);

    let popup_h = (shown_rows as u16) + 2;
    let popup_w = ((cols * col_width) as u16 + 2).min(host_area.width);
    let popup_y = if anchor_bottom {
        host_area.y + host_area.height.saturating_sub(popup_h)
    } else {
        host_area.y
    };
    let popup_rect = Rect {
        x: host_area.x,
        y: popup_y,
        width: popup_w,
        height: popup_h,
    };

    let selected_row = menu.selected / cols;
    let row_offset = selected_row.saturating_sub(shown_rows.saturating_sub(1));

    let mut rows: Vec<Line<'static>> = Vec::with_capacity(shown_rows);
    for r in row_offset..(row_offset + shown_rows).min(total_rows) {
        let mut spans = Vec::with_capacity(cols);
        for c in 0..cols {
            let idx = r * cols + c;
            if let Some(s) = menu.suggestions.get(idx) {
                let padded = format!(" {:<width$}", s.value, width = col_width - 1);
                let style = if idx == menu.selected {
                    Style::default()
                        .fg(Color::Black)
                        .bg(Color::Cyan)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(Color::White)
                };
                spans.push(Span::styled(padded, style));
            }
        }
        rows.push(Line::from(spans));
    }

    frame.render_widget(Clear, popup_rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Cyan))
        .title(Span::styled(
            format!(" completions ({}/{}) ", menu.selected + 1, menu.suggestions.len()),
            Style::default().fg(Color::Cyan),
        ));
    frame.render_widget(Paragraph::new(Text::from(rows)).block(block), popup_rect);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_layout_adapts_to_aspect_ratio() {
        let wide = Rect::new(0, 0, 120, 40);
        assert_eq!(compute_pane_rects(wide, 1, 0, false).len(), 1);

        let two_wide = compute_pane_rects(wide, 2, 0, false);
        assert_eq!(two_wide.len(), 2);
        assert_eq!(two_wide[0].1.width, 60);
        assert_eq!(two_wide[1].1.width, 60);

        let tall = Rect::new(0, 0, 60, 40);
        let two_tall = compute_pane_rects(tall, 2, 0, false);
        assert_eq!(two_tall.len(), 2);
        assert_eq!(two_tall[0].1.height, 20);
        assert_eq!(two_tall[1].1.height, 20);

        let three = compute_pane_rects(wide, 3, 0, false);
        assert_eq!(three.len(), 3);
        assert_eq!(three[2].1.width, 120);

        let zoomed = compute_pane_rects(wide, 3, 2, true);
        assert_eq!(zoomed, vec![(2, wide)]);
    }
}
