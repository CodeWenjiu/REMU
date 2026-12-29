use remu_types::ExitCode;

/// Why a node stopped without exiting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HaltReason {
    /// The step budget ran out.
    StepLimit,
    Budget(&'static str),
    Watchdog,
    Difftest,
    /// A breakpoint matched the next PC.
    Breakpoint(u32),
    /// A stop request (Ctrl+C or an explicit stop command).
    User,
    /// The run failed; the error itself is reported separately.
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RunState {
    #[default]
    Idle,
    Running,
    Halted(HaltReason),
    Exited(ExitCode),
}

impl RunState {
    pub fn complete(self) -> bool {
        self == Self::Exited(ExitCode::Good)
    }

    pub fn reason(self) -> &'static str {
        match self {
            RunState::Idle => "not_started",
            RunState::Running => "running",
            RunState::Exited(ExitCode::Good) => "success",
            RunState::Exited(ExitCode::Bad) => "program_failure",
            RunState::Halted(halt) => match halt {
                HaltReason::Breakpoint(_) => "breakpoint",
                HaltReason::StepLimit => "step_limit",
                HaltReason::User => "interrupted",
                HaltReason::Budget(limit) => limit,
                HaltReason::Watchdog => "watchdog",
                HaltReason::Difftest => "difftest_failure",
                HaltReason::Error => "tool_error",
            },
        }
    }
}

/// Outcome of a run (e.g. run_steps). Propagated to debugger and CLI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunOutcome {
    /// The command did not run the machine (inspection/configuration) or it
    /// changed no run state.
    Done,
    /// The machine stopped without exiting.
    Stopped(HaltReason),
    /// Program requested exit (e.g. ecall).
    ProgramExit(ExitCode),
}

impl RunOutcome {
    pub fn budget_exhausted(self) -> bool {
        matches!(self, Self::Stopped(HaltReason::Budget(_)))
    }

    /// A failing exit takes precedence over any successful exit or stop.
    #[inline(always)]
    pub fn or_else(self, other: RunOutcome) -> RunOutcome {
        match (self, other) {
            (RunOutcome::ProgramExit(ExitCode::Bad), _) => self,
            (_, RunOutcome::ProgramExit(ExitCode::Bad)) => other,
            (RunOutcome::Stopped(HaltReason::Budget(_)), _) => self,
            (_, RunOutcome::Stopped(HaltReason::Budget(_))) => other,
            (RunOutcome::ProgramExit(_), _) => self,
            (_, RunOutcome::ProgramExit(_)) => other,
            (RunOutcome::Stopped(_), _) => self,
            (RunOutcome::Done, other) => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_wins_over_stop() {
        let exit = RunOutcome::ProgramExit(ExitCode::Good);
        let stop = RunOutcome::Stopped(HaltReason::Breakpoint(0x8000_0000));
        assert_eq!(stop.or_else(exit), exit);
        assert_eq!(exit.or_else(stop), exit);
    }

    #[test]
    fn stop_is_not_erased_by_done() {
        let stop = RunOutcome::Stopped(HaltReason::Breakpoint(0x8000_0000));
        assert_eq!(stop.or_else(RunOutcome::Done), stop);
        assert_eq!(RunOutcome::Done.or_else(stop), stop);
    }

    #[test]
    fn first_stop_wins() {
        let first = RunOutcome::Stopped(HaltReason::Breakpoint(0x8000_0000));
        let second = RunOutcome::Stopped(HaltReason::StepLimit);
        assert_eq!(first.or_else(second), first);
    }
}
