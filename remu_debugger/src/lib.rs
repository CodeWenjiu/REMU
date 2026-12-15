use std::io::IsTerminal;
use std::sync::Arc;

use clap::Parser;

remu_macro::mod_pub!(prelude);
remu_macro::mod_pub!(crate, flow);
remu_macro::mod_prv!(error, compound_command, output);

pub use compound_command::{CommandExpr, Op, ParseError, parse_expression, startup_to_expr};
pub use error::DebuggerError;
pub use flow::command::{
    BreakpointCmd, Command, ContinueTarget, DebuggerCommand, get_command_graph,
};
pub use flow::generic::DebuggerRunner;
pub use flow::option::{DebuggerOption, NodeSpec};

pub use remu_harness::ErrorStyle;
use remu_harness::{CpuOption, Harness, NodeId, NodeSpawner, NodeState};
pub use remu_harness::{
    Console, HaltReason, Interrupt, PlatformConfig, RunOutcome, StatArgs, StatOutput,
};
pub use remu_harness::NodeState as DebuggerNodeState;

use crate::output::{HubConsole, OutputHub};
pub use remu_types::ExitCode;
use remu_types::TracerDyn;

/// What the CLI should do after running startup commands.
pub enum StartupDecision {
    /// Enter the interactive REPL (non-batch mode).
    EnterRepl,
    /// Leave the run (batch mode), reporting what the startup left behind so the
    /// frontend can turn a failing program exit into a non-zero status.
    Exit(RunOutcome),
    /// Exit with failure (batch mode, startup command failed; detail already printed).
    ExitErr,
}

pub enum ParsedItem {
    Run(Command),
    Display(String),
}

pub struct Debugger {
    harness: Harness,
    /// Processor that inspection commands target; changed by `select`.
    focus: NodeId,
    /// Per-node console output (live view + buffered tails).
    output: Arc<OutputHub>,
}

impl Debugger {
    pub fn new(
        opt: DebuggerOption,
        make_tracer: impl Fn(NodeId, &CpuOption) -> TracerDyn + Send + Sync + 'static,
        interrupt: Arc<Interrupt>,
        spawner: Arc<NodeSpawner>,
    ) -> Self {
        let sim = opt.simulator_option();
        let harness = Harness::new(sim, make_tracer, interrupt, spawner);
        let output = Arc::new(OutputHub::new(
            harness.node_ids().count(),
            Box::new(std::io::stdout()),
        ));
        harness
            .set_console(|id| Arc::new(HubConsole::new(Arc::clone(&output), id)))
            .expect("failed to install the console sink");
        Self {
            harness,
            focus: NodeId(0),
            output,
        }
    }

    #[inline(always)]
    pub fn node_state(&self, id: NodeId) -> Option<NodeState> {
        self.harness.node_state(id)
    }

    #[inline(always)]
    pub fn is_node_running(&self, id: NodeId) -> bool {
        self.harness.is_pending(id) || self.harness.node_state(id) == Some(NodeState::Running)
    }

    #[inline(always)]
    pub fn contains_node(&self, id: NodeId) -> bool {
        self.harness.contains(id)
    }

    pub fn set_console(
        &self,
        make: impl FnMut(NodeId) -> Arc<dyn Console>,
    ) -> Result<(), DebuggerError> {
        self.harness
            .set_console(make)
            .map_err(DebuggerError::CommandExec)
    }

    pub fn start_node(&self, id: NodeId, max_steps: Option<usize>) -> Result<(), DebuggerError> {
        self.ensure_idle(&[id])?;
        self.harness
            .start(id, max_steps)
            .map_err(DebuggerError::CommandExec)
    }

    pub fn try_wait_node(&self, id: NodeId) -> Option<Result<RunOutcome, DebuggerError>> {
        self.harness
            .try_wait(id)
            .map(|r| r.map_err(DebuggerError::CommandExec))
    }

    pub fn trip_stop_node(&self, id: NodeId) -> Result<(), DebuggerError> {
        self.harness
            .trip_stop(id)
            .map_err(DebuggerError::CommandExec)
    }

    pub fn trip_stop_all(&self) {
        self.harness.trip_stop_all();
    }

    pub fn parse_command_line(&self, line: &str) -> Result<Vec<ParsedItem>, DebuggerError> {
        let expr = compound_command::parse_expression(line)?;
        self.parse_expr_items(&expr)
    }

    pub fn parse_startup(&self, startup: &[String]) -> Result<Vec<ParsedItem>, DebuggerError> {
        let expr = compound_command::startup_to_expr(startup)?;
        self.parse_expr_items(&expr)
    }

    fn parse_expr_items(&self, expr: &CommandExpr) -> Result<Vec<ParsedItem>, DebuggerError> {
        let CommandExpr { first, tail } = expr;
        let mut out = Vec::new();
        for block in std::iter::once(first).chain(tail.iter().map(|(_, b)| b)) {
            if block.is_empty() {
                continue;
            }
            let mut argv = Vec::with_capacity(block.len() + 1);
            argv.push(env!("CARGO_PKG_NAME").to_string());
            argv.extend_from_slice(block);

            match DebuggerCommand::try_parse_from(argv) {
                Ok(v) => out.push(ParsedItem::Run(v.command)),
                Err(e) if is_display_request(&e) => {
                    out.push(ParsedItem::Display(render_clap_error(&e)));
                }
                Err(e) => return Err(DebuggerError::CommandParse(render_clap_error(&e))),
            }
        }
        Ok(out)
    }

    pub fn exec_sync_on(&self, id: NodeId, command: Command) -> Result<(), DebuggerError> {
        self.ensure_idle(&[id])?;
        match command {
            Command::Func { subcmd } => self
                .harness
                .func(id, subcmd)
                .map_err(DebuggerError::CommandExec),
            Command::State { subcmd } => self
                .harness
                .state(id, subcmd)
                .map_err(DebuggerError::CommandExec),
            Command::RefState { subcmd } => self
                .harness
                .ref_state(id, subcmd)
                .map_err(DebuggerError::CommandExec),
            Command::Breakpoint { subcmd } => match subcmd {
                BreakpointCmd::Set { addr } => self
                    .harness
                    .set_breakpoint(id, addr)
                    .map_err(DebuggerError::CommandExec),
                BreakpointCmd::Del { addr } => self
                    .harness
                    .del_breakpoint(id, addr)
                    .map_err(DebuggerError::CommandExec),
                BreakpointCmd::Print => self
                    .harness
                    .print_breakpoints(id)
                    .map_err(DebuggerError::CommandExec),
            },
            Command::Stat(args) => self
                .harness
                .stat(id, args)
                .map_err(DebuggerError::CommandExec),
            Command::Quit => Err(DebuggerError::ExitRequested),
            _ => Ok(()),
        }
    }

    /// The processor that inspection commands target.
    #[inline(always)]
    pub fn focus(&self) -> NodeId {
        self.focus
    }

    /// Run startup commands. The returned [`StartupDecision`] tells the caller
    /// whether to enter the REPL or exit (and with which exit code).
    /// Error detail is consumed (printed) inside this method; callers only see
    /// the decision.
    pub fn run_startup(&mut self, opt: &DebuggerOption) -> StartupDecision {
        let result = crate::compound_command::startup_to_expr(&opt.startup)
            .map_err(DebuggerError::from)
            .and_then(|expr| self.execute_command_expr(&expr));
        if matches!(result, Err(DebuggerError::ExitRequested)) {
            if opt.batch {
                let _ = self.output.flush_all();
            }
            return StartupDecision::Exit(RunOutcome::Done);
        }
        let batch_decision = match &result {
            Ok(outcome) => StartupDecision::Exit(*outcome),
            Err(e) => {
                eprintln!("startup execution error: {}", e);
                StartupDecision::ExitErr
            }
        };
        if opt.batch {
            let _ = self.output.flush_all();
            batch_decision
        } else {
            StartupDecision::EnterRepl
        }
    }

    pub fn execute_line(&mut self, buffer: String) -> Result<RunOutcome, DebuggerError> {
        let expr = compound_command::parse_expression(&buffer)?;
        self.execute_command_expr(&expr)
    }

    pub fn execute_command_expr(
        &mut self,
        expr: &CommandExpr,
    ) -> Result<RunOutcome, DebuggerError> {
        let CommandExpr { first, tail } = expr;

        let mut commands = Vec::new();
        for block in std::iter::once(first).chain(tail.iter().map(|(_, b)| b)) {
            if block.is_empty() {
                continue;
            }
            if let BlockAction::Run(cmd) = self.parse_block(block)? {
                commands.push(cmd);
            }
        }

        let mut outcome = RunOutcome::Done;
        for cmd in commands {
            outcome = outcome.or_else(self.execute_parsed(cmd.command)?);
        }
        Ok(outcome)
    }

    fn parse_block(&self, tokens: &[String]) -> Result<BlockAction, DebuggerError> {
        let mut argv = Vec::with_capacity(tokens.len() + 1);
        argv.push(env!("CARGO_PKG_NAME").to_string());
        argv.extend_from_slice(tokens);

        match DebuggerCommand::try_parse_from(argv) {
            Ok(v) => Ok(BlockAction::Run(v)),
            Err(e) if is_display_request(&e) => {
                let _ = e.print();
                Ok(BlockAction::Displayed)
            }
            Err(e) => Err(DebuggerError::CommandParse(render_clap_error(&e))),
        }
    }

    fn execute_parsed(&mut self, command: Command) -> Result<RunOutcome, DebuggerError> {
        if matches!(
            &command,
            Command::Func { .. }
                | Command::State { .. }
                | Command::RefState { .. }
                | Command::Breakpoint { .. }
                | Command::Stat(_)
        ) {
            self.ensure_idle(&[self.focus])?;
        }

        match command {
            Command::Step { times } => {
                self.ensure_idle(&[self.focus])?;
                self.harness
                    .run(self.focus, Some(times))
                    .map_err(DebuggerError::CommandExec)
            }
            Command::Continue { target } => {
                let ids = match target {
                    ContinueTarget::Focus => vec![self.focus],
                    ContinueTarget::All => self.harness.node_ids().collect(),
                };
                self.ensure_idle(&ids)?;
                match target {
                    ContinueTarget::Focus => self.harness.run(self.focus, None),
                    ContinueTarget::All => self.harness.run_all(ids, None),
                }
                .map_err(DebuggerError::CommandExec)
            }
            Command::Stop => self.harness.stop().map_err(DebuggerError::CommandExec),
            Command::Select { node } => {
                let id = NodeId(node);
                if !self.harness.contains(id) {
                    return Err(DebuggerError::UnknownNode(id));
                }
                self.focus = id;
                self.output.set_focus(id);
                let _ = self.output.flush(id);
                Ok(RunOutcome::Done)
            }
            Command::Func { subcmd } => self
                .harness
                .func(self.focus, subcmd)
                .map_err(DebuggerError::CommandExec)
                .map(|()| RunOutcome::Done),
            Command::State { subcmd } => self
                .harness
                .state(self.focus, subcmd)
                .map_err(DebuggerError::CommandExec)
                .map(|()| RunOutcome::Done),
            Command::RefState { subcmd } => self
                .harness
                .ref_state(self.focus, subcmd)
                .map_err(DebuggerError::CommandExec)
                .map(|()| RunOutcome::Done),
            Command::Breakpoint { subcmd } => match subcmd {
                BreakpointCmd::Set { addr } => self
                    .harness
                    .set_breakpoint(self.focus, addr)
                    .map_err(DebuggerError::CommandExec)
                    .map(|()| RunOutcome::Done),
                BreakpointCmd::Del { addr } => self
                    .harness
                    .del_breakpoint(self.focus, addr)
                    .map_err(DebuggerError::CommandExec)
                    .map(|()| RunOutcome::Done),
                BreakpointCmd::Print => self
                    .harness
                    .print_breakpoints(self.focus)
                    .map_err(DebuggerError::CommandExec)
                    .map(|()| RunOutcome::Done),
            },
            Command::Stat(args) => self
                .harness
                .stat(self.focus, args)
                .map_err(DebuggerError::CommandExec)
                .map(|()| RunOutcome::Done),
            Command::Quit => Err(DebuggerError::ExitRequested),
        }
    }

    fn ensure_idle(&self, ids: &[NodeId]) -> Result<(), DebuggerError> {
        for &id in ids {
            if self.is_node_running(id) {
                return Err(DebuggerError::NodeRunning(id));
            }
        }
        Ok(())
    }
}

enum BlockAction {
    Run(DebuggerCommand),
    Displayed,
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
    use super::*;

    #[test]
    fn help_is_a_display_request_not_a_failure() {
        let e = DebuggerCommand::try_parse_from(["remu_debugger", "help"]).unwrap_err();
        assert!(is_display_request(&e), "{e}");
    }

    #[test]
    fn unknown_command_is_a_real_failure() {
        let e = DebuggerCommand::try_parse_from(["remu_debugger", "frobnicate"]).unwrap_err();
        assert!(!is_display_request(&e), "{e}");
    }

    #[test]
    fn stat_json_output_keeps_the_query_separate() {
        let parsed = DebuggerCommand::try_parse_from([
            "remu_debugger",
            "stat",
            "json",
            "target/stats.json",
            "raw",
        ])
        .unwrap();
        match parsed.command {
            Command::Stat(StatArgs {
                output: Some(StatOutput::Json { path, query }),
                query: None,
            }) => {
                assert_eq!(path, std::path::PathBuf::from("target/stats.json"));
                assert_eq!(query.as_deref(), Some("raw"));
            }
            other => panic!("expected stat json, got {other:?}"),
        }
    }

    #[test]
    fn select_parses() {
        let parsed = DebuggerCommand::try_parse_from(["remu_debugger", "select", "0"]).unwrap();
        assert!(matches!(parsed.command, Command::Select { node: 0 }));
    }

    #[test]
    fn continue_defaults_to_focus_and_accepts_all() {
        let parsed = DebuggerCommand::try_parse_from(["remu_debugger", "continue"]).unwrap();
        assert!(matches!(
            parsed.command,
            Command::Continue {
                target: ContinueTarget::Focus
            }
        ));

        let parsed = DebuggerCommand::try_parse_from(["remu_debugger", "continue", "all"]).unwrap();
        assert!(matches!(
            parsed.command,
            Command::Continue {
                target: ContinueTarget::All
            }
        ));
    }

    #[test]
    fn stop_parses() {
        let parsed = DebuggerCommand::try_parse_from(["remu_debugger", "stop"]).unwrap();
        assert!(matches!(parsed.command, Command::Stop));
    }
}
