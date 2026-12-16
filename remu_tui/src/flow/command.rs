use std::io::IsTerminal;

use clap::{CommandFactory, Parser, builder::styling};
use petgraph::graph::{Graph, NodeIndex};
use remu_debugger::{CommandExpr, DebuggerError, parse_expression, startup_to_expr};
use remu_fmt::parse_prefixed_uint;

fn populate_graph(cmd: &clap::Command, graph: &mut Graph<String, ()>, parent: NodeIndex) {
    let mut has_children = false;

    for sub in cmd.get_subcommands() {
        has_children = true;
        let idx = graph.add_node(sub.get_name().to_string());
        graph.add_edge(parent, idx, ());
        populate_graph(sub, graph, idx);
    }

    // For any node that has subcommands, also add an implicit `help` child
    if has_children {
        let help_idx = graph.add_node("help".to_string());
        graph.add_edge(parent, help_idx, ());
    }
}

/// Build a command graph for hierarchical completion.
/// Returns the graph and the root node index.
pub(crate) fn get_command_graph() -> (Graph<String, ()>, NodeIndex) {
    let mut graph = Graph::<String, ()>::new();
    let root = graph.add_node(env!("CARGO_PKG_NAME").to_string());
    let command = DebuggerCommand::command();
    populate_graph(&command, &mut graph, root);
    (graph, root)
}

#[derive(clap::Parser, Debug)]
#[command(
    author,
    version,
    about,
    disable_help_flag = true,
    disable_version_flag = true,
    styles = styling::Styles::styled()
    .header(styling::AnsiColor::Green.on_default().bold())
    .usage(styling::AnsiColor::Green.on_default().bold())
    .literal(styling::AnsiColor::Blue.on_default().bold())
    .placeholder(styling::AnsiColor::Cyan.on_default())
)]
pub(crate) struct DebuggerCommand {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, clap::Subcommand)]
pub(crate) enum Command {
    /// continue the emulator
    Continue {
        /// `focus` runs only the focused processor; `all` runs every processor
        #[arg(value_enum, default_value = "focus")]
        target: ContinueTarget,
    },

    /// Stop every processor at its next instruction boundary
    Stop,

    /// Step
    Step {
        /// Number of steps to take
        #[arg(default_value_t = 1)]
        times: usize,
    },

    #[command(flatten)]
    Node(remu_debugger::Command),

    /// Select the processor for subsequent commands
    Select {
        /// Processor id (zero-based)
        #[arg(value_parser = parse_prefixed_uint::<usize>)]
        node: usize,
    },

    /// Quit the debugger
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum ContinueTarget {
    /// Run only the focused processor
    Focus,
    /// Run every processor until all have halted or exited
    All,
}

pub(crate) enum ParsedItem {
    Run(Command),
    Display(String),
}

pub(crate) fn parse_command_line(line: &str) -> Result<Vec<ParsedItem>, DebuggerError> {
    parse_expr_items(parse_expression(line)?)
}

pub(crate) fn parse_startup(startup: &[String]) -> Result<Vec<ParsedItem>, DebuggerError> {
    parse_expr_items(startup_to_expr(startup)?)
}

fn parse_expr_items(expr: CommandExpr) -> Result<Vec<ParsedItem>, DebuggerError> {
    let mut items = Vec::new();
    let blocks = std::iter::once(expr.first).chain(expr.tail.into_iter().map(|(_, block)| block));
    for block in blocks.filter(|block| !block.is_empty()) {
        let argv = std::iter::once(env!("CARGO_PKG_NAME").to_owned()).chain(block);
        match DebuggerCommand::try_parse_from(argv) {
            Ok(v) => items.push(ParsedItem::Run(v.command)),
            Err(e) if is_display_request(&e) => {
                items.push(ParsedItem::Display(render_clap_error(&e)));
            }
            Err(e) => return Err(DebuggerError::CommandParse(render_clap_error(&e))),
        }
    }
    Ok(items)
}

fn is_display_request(e: &clap::Error) -> bool {
    use clap::error::ErrorKind::*;
    matches!(
        e.kind(),
        DisplayHelp | DisplayHelpOnMissingArgumentOrSubcommand | DisplayVersion
    )
}

fn render_clap_error(e: &clap::Error) -> String {
    let no_color = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
    let rendered = if !no_color && std::io::stderr().is_terminal() {
        e.render().ansi().to_string()
    } else {
        e.render().to_string()
    };
    rendered.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use remu_debugger::{BreakpointCmd, StatArgs, StatOutput};

    use super::*;

    #[test]
    fn help_is_a_display_request_not_a_failure() {
        let items = parse_command_line("help").unwrap();
        assert!(matches!(&items[..], [ParsedItem::Display(text)] if text.contains("breakpoint")));
    }

    #[test]
    fn unknown_command_is_a_real_failure() {
        assert!(matches!(
            parse_command_line("step and frobnicate"),
            Err(DebuggerError::CommandParse(_))
        ));
    }

    #[test]
    fn startup_and_interactive_commands_use_the_same_separators() {
        let line = "{ step 2 } and { select 1 } or { breakpoint print }";
        let tokens: Vec<_> = line.split_whitespace().map(str::to_owned).collect();
        for items in [
            parse_command_line(line).unwrap(),
            parse_startup(&tokens).unwrap(),
        ] {
            assert!(matches!(
                &items[..],
                [
                    ParsedItem::Run(Command::Step { times: 2 }),
                    ParsedItem::Run(Command::Select { node: 1 }),
                    ParsedItem::Run(Command::Node(remu_debugger::Command::Breakpoint {
                        subcmd: BreakpointCmd::Print
                    }))
                ]
            ));
        }
        assert!(parse_startup(&[]).unwrap().is_empty());
    }

    #[test]
    fn stat_json_output_keeps_the_query_separate() {
        let parsed = DebuggerCommand::try_parse_from([
            "remu_tui",
            "stat",
            "json",
            "target/stats.json",
            "raw",
        ])
        .unwrap();
        match parsed.command {
            Command::Node(remu_debugger::Command::Stat(StatArgs {
                output: Some(StatOutput::Json { path, query }),
                query: None,
            })) => {
                assert_eq!(path, std::path::PathBuf::from("target/stats.json"));
                assert_eq!(query.as_deref(), Some("raw"));
            }
            other => panic!("expected stat json, got {other:?}"),
        }
    }

    #[test]
    fn select_parses() {
        let parsed = DebuggerCommand::try_parse_from(["remu_tui", "select", "0"]).unwrap();
        assert!(matches!(parsed.command, Command::Select { node: 0 }));
    }

    #[test]
    fn continue_defaults_to_focus_and_accepts_all() {
        let parsed = DebuggerCommand::try_parse_from(["remu_tui", "continue"]).unwrap();
        assert!(matches!(
            parsed.command,
            Command::Continue {
                target: ContinueTarget::Focus
            }
        ));

        let parsed = DebuggerCommand::try_parse_from(["remu_tui", "continue", "all"]).unwrap();
        assert!(matches!(
            parsed.command,
            Command::Continue {
                target: ContinueTarget::All
            }
        ));
    }

    #[test]
    fn stop_parses() {
        let parsed = DebuggerCommand::try_parse_from(["remu_tui", "stop"]).unwrap();
        assert!(matches!(parsed.command, Command::Stop));
    }
}
