use petgraph::graph::{Graph, NodeIndex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Span {
    pub(super) start: usize,
    pub(super) end: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Suggestion {
    pub(super) value: String,
    pub(super) span: Span,
    pub(super) append_whitespace: bool,
}

#[derive(Clone)]
pub(super) struct RemuCompleter {
    graph: Graph<String, ()>,
    root: NodeIndex,
}

impl RemuCompleter {
    pub(super) fn new(graph: Graph<String, ()>, root: NodeIndex) -> Self {
        Self { graph, root }
    }

    pub(super) fn complete(&self, line: &str, pos: usize) -> Vec<Suggestion> {
        if let Some((inner, inner_pos, base)) = Self::current_brace_scope(line, pos) {
            let mut out = self.complete_within_graph(inner, inner_pos);
            for s in &mut out {
                s.span = Span {
                    start: base + s.span.start,
                    end: base + s.span.end,
                };
            }
            return out;
        }

        let structural = self.complete_structural_outside_braces(line, pos);
        if !structural.is_empty() {
            return structural;
        }

        self.complete_within_graph(line, pos)
    }

    fn current_brace_scope(line: &str, pos: usize) -> Option<(&str, usize, usize)> {
        if pos > line.len() {
            return None;
        }

        let mut stack: Vec<usize> = Vec::new();
        for (i, b) in line.as_bytes().iter().enumerate().take(pos) {
            match *b {
                b'{' => stack.push(i),
                b'}' => {
                    let _ = stack.pop();
                }
                _ => {}
            }
        }

        let open = *stack.last()?;
        if pos <= open {
            return None;
        }

        let mut depth: isize = 0;
        let mut close: Option<usize> = None;
        for (i_rel, b) in line.as_bytes()[pos..].iter().enumerate() {
            match *b {
                b'{' => depth += 1,
                b'}' => {
                    if depth == 0 {
                        close = Some(pos + i_rel);
                        break;
                    }
                    depth -= 1;
                }
                _ => {}
            }
        }

        let close = close.unwrap_or(line.len());
        let inner_start = open + 1;
        if inner_start > close || close > line.len() {
            return None;
        }

        Some((&line[inner_start..close], pos.saturating_sub(inner_start), inner_start))
    }

    fn complete_within_graph(&self, line: &str, pos: usize) -> Vec<Suggestion> {
        let prefix = &line[..pos.min(line.len())];
        let mut parts: Vec<&str> = prefix.split_whitespace().collect();
        if prefix.ends_with(char::is_whitespace) || parts.is_empty() {
            parts.push("");
        }

        let mut current = self.root;
        for token in parts.iter().take(parts.len().saturating_sub(1)) {
            if let Some(next) = self
                .graph
                .neighbors(current)
                .find(|n| self.graph[*n] == *token)
            {
                current = next;
            } else {
                return vec![];
            }
        }

        let needle = parts.last().copied().unwrap_or_default();
        let start = pos.saturating_sub(needle.len());

        let mut out: Vec<Suggestion> = self
            .graph
            .neighbors(current)
            .filter_map(|child| {
                let name = &self.graph[child];
                if name.starts_with(needle) {
                    Some(Suggestion {
                        value: name.clone(),
                        span: Span { start, end: pos },
                        append_whitespace: true,
                    })
                } else {
                    None
                }
            })
            .collect();
        out.sort_by(|a, b| a.value.cmp(&b.value));
        out
    }

    fn complete_structural_outside_braces(&self, line: &str, pos: usize) -> Vec<Suggestion> {
        if pos > line.len() || line.trim().is_empty() || pos != line.len() {
            return vec![];
        }

        let bytes = line.as_bytes();
        let mut i = bytes.len().saturating_sub(1);
        while i > 0 && bytes[i].is_ascii_whitespace() {
            i = i.saturating_sub(1);
        }
        if bytes[i] != b'}' {
            return vec![];
        }

        let mut depth: isize = 0;
        let mut j = i;
        loop {
            match bytes[j] {
                b'}' => depth += 1,
                b'{' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            if j == 0 {
                return vec![];
            }
            j -= 1;
        }

        let span = Span { start: pos, end: pos };
        vec![
            Suggestion {
                value: " and {".to_string(),
                span,
                append_whitespace: false,
            },
            Suggestion {
                value: " or {".to_string(),
                span,
                append_whitespace: false,
            },
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completes_command_prefix_at_root() {
        let (graph, root) = crate::flow::command::get_command_graph();
        let completer = RemuCompleter::new(graph, root);
        let result = completer.complete("cont", 4);
        assert!(result.iter().any(|s| s.value == "continue"), "got {result:?}");
    }

    #[test]
    fn completes_inside_braces_with_remapped_span() {
        let (graph, root) = crate::flow::command::get_command_graph();
        let completer = RemuCompleter::new(graph, root);
        let line = "{ cont";
        let result = completer.complete(line, line.len());
        let suggestion = result
            .iter()
            .find(|s| s.value == "continue")
            .expect("continue suggested inside the block");
        assert_eq!((suggestion.span.start, suggestion.span.end), (2, 6));
    }
}
