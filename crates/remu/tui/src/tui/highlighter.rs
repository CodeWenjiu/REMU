use petgraph::graph::{Graph, NodeIndex};
use ratatui::style::{Color, Style};
use winnow::prelude::*;
use winnow::token::take_while;

use crate::flow::command::DebuggerCommand;

#[derive(Clone)]
pub(super) struct RemuHighlighter {
    graph: Graph<String, ()>,
    root: NodeIndex,
}

impl RemuHighlighter {
    pub(super) fn new(graph: Graph<String, ()>, root: NodeIndex) -> Self {
        Self { graph, root }
    }

    fn is_valid_command(&self, current: NodeIndex, token: &str) -> Option<NodeIndex> {
        self.graph
            .neighbors(current)
            .find(|n| self.graph[*n] == token)
    }

    pub(super) fn highlight(&self, line: &str) -> Vec<(Style, String)> {
        let mut out: Vec<(Style, String)> = Vec::new();

        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        enum TokKind {
            Ws,
            LBrace,
            RBrace,
            Word,
        }

        #[derive(Debug, Clone)]
        struct Tok<'a> {
            kind: TokKind,
            text: &'a str,
            end: usize,
        }

        fn parse_one<'a>(input: &mut &'a str, offset: usize) -> winnow::Result<Tok<'a>> {
            if input.starts_with(char::is_whitespace) {
                let ws = take_while(1.., |c: char| c.is_whitespace()).parse_next(input)?;
                let len = ws.len();
                return Ok(Tok {
                    kind: TokKind::Ws,
                    text: ws,
                    end: offset + len,
                });
            }
            if input.starts_with('{') {
                "{".parse_next(input)?;
                return Ok(Tok {
                    kind: TokKind::LBrace,
                    text: "{",
                    end: offset + 1,
                });
            }
            if input.starts_with('}') {
                "}".parse_next(input)?;
                return Ok(Tok {
                    kind: TokKind::RBrace,
                    text: "}",
                    end: offset + 1,
                });
            }
            let word = take_while(1.., |c: char| !c.is_whitespace() && c != '{' && c != '}')
                .parse_next(input)?;
            let len = word.len();
            Ok(Tok {
                kind: TokKind::Word,
                text: word,
                end: offset + len,
            })
        }

        fn tokenize(line: &str) -> Vec<Tok<'_>> {
            let mut toks = Vec::new();
            let mut rest = line;
            let mut offset = 0usize;

            while !rest.is_empty() {
                let before = rest.len();
                match parse_one(&mut rest, offset) {
                    Ok(tok) => {
                        offset = tok.end;
                        toks.push(tok);
                    }
                    Err(_) => {
                        let b = &rest[..1];
                        toks.push(Tok {
                            kind: TokKind::Word,
                            text: b,
                            end: offset + 1,
                        });
                        rest = &rest[1..];
                        offset += 1;
                    }
                }
                if rest.len() == before {
                    break;
                }
            }
            toks
        }

        fn is_ws_byte(b: u8) -> bool {
            matches!(b, b' ' | b'\t' | b'\n' | b'\r')
        }

        fn is_operator_token(word: &str, next_byte: Option<u8>) -> bool {
            matches!(word, "and" | "or") && next_byte.is_none_or(is_ws_byte)
        }

        let toks = tokenize(line);
        let mut current = self.root;
        let mut in_brace = false;
        let mut seg_start = 0usize;
        let mut expect_block = true;

        let is_top_level_op_at = |i: usize, in_brace: bool| -> bool {
            if in_brace {
                return false;
            }
            let t = &toks[i];
            if t.kind != TokKind::Word {
                return false;
            }
            let next_byte = line.as_bytes().get(t.end).copied();
            is_operator_token(t.text, next_byte)
        };

        fn flush_segment(
            out: &mut Vec<(Style, String)>,
            toks: &[Tok<'_>],
            seg_start: usize,
            seg_end: usize,
            highlighter: &RemuHighlighter,
            mut current: NodeIndex,
        ) -> NodeIndex {
            let mut argv: Vec<String> = vec![env!("CARGO_PKG_NAME").to_string()];
            for tok in &toks[seg_start..seg_end] {
                if tok.kind == TokKind::Word {
                    argv.push(tok.text.to_string());
                }
            }

            let clap_valid = match <DebuggerCommand as clap::Parser>::try_parse_from(argv) {
                Ok(_) => true,
                Err(e) => matches!(
                    e.kind(),
                    clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion
                ),
            };

            if clap_valid {
                for tok in &toks[seg_start..seg_end] {
                    out.push((Style::default().fg(Color::Green), tok.text.to_string()));
                }
                return current;
            }

            for tok in &toks[seg_start..seg_end] {
                match tok.kind {
                    TokKind::Ws => out.push((Style::default(), tok.text.to_string())),
                    TokKind::LBrace | TokKind::RBrace => {
                        out.push((Style::default().fg(Color::Red), tok.text.to_string()));
                    }
                    TokKind::Word => {
                        let token = tok.text;
                        if token == "and" || token == "or" {
                            out.push((Style::default().fg(Color::Red), token.to_string()));
                            current = highlighter.root;
                            continue;
                        }
                        if let Some(next) = highlighter.is_valid_command(current, token) {
                            out.push((Style::default().fg(Color::Yellow), token.to_string()));
                            current = next;
                        } else {
                            out.push((Style::default().fg(Color::Red), token.to_string()));
                        }
                    }
                }
            }
            current
        }

        let mut i = 0usize;
        while i < toks.len() {
            let tok = &toks[i];
            match tok.kind {
                TokKind::Ws => i += 1,
                TokKind::LBrace => {
                    if i > seg_start {
                        let _ = flush_segment(&mut out, &toks, seg_start, i, self, current);
                    }
                    let valid = expect_block && !in_brace;
                    out.push((
                        Style::default().fg(if valid { Color::Cyan } else { Color::Red }),
                        "{".to_string(),
                    ));
                    in_brace = valid;
                    expect_block = false;
                    current = self.root;
                    seg_start = i + 1;
                    i += 1;
                }
                TokKind::RBrace => {
                    if i > seg_start {
                        let _ = flush_segment(&mut out, &toks, seg_start, i, self, self.root);
                    }
                    let valid = in_brace;
                    out.push((
                        Style::default().fg(if valid { Color::Cyan } else { Color::Red }),
                        "}".to_string(),
                    ));
                    in_brace = false;
                    expect_block = false;
                    current = self.root;
                    seg_start = i + 1;
                    i += 1;
                }
                TokKind::Word => {
                    if is_top_level_op_at(i, in_brace) {
                        if i > seg_start {
                            let _ = flush_segment(&mut out, &toks, seg_start, i, self, current);
                        }
                        let valid = !in_brace && !expect_block;
                        out.push((
                            Style::default().fg(if valid { Color::Cyan } else { Color::Red }),
                            tok.text.to_string(),
                        ));
                        expect_block = true;
                        current = self.root;
                        seg_start = i + 1;
                        i += 1;
                    } else {
                        expect_block = false;
                        i += 1;
                    }
                }
            }
        }

        if seg_start < toks.len() {
            let _ = flush_segment(&mut out, &toks, seg_start, toks.len(), self, current);
        }

        out
    }
}
