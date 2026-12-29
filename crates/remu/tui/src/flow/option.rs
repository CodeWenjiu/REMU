use clap::builder::styling;
use remu_debugger::DebuggerOption;

#[derive(clap::Parser, Debug)]
#[command(
    name = "remu_tui",
    mut_group("RunOptions", |group| group.requires("batch")),
    author,
    version,
    about,
    styles = styling::Styles::styled()
    .header(styling::AnsiColor::Green.on_default().bold())
    .usage(styling::AnsiColor::Green.on_default().bold())
    .literal(styling::AnsiColor::Blue.on_default().bold())
    .placeholder(styling::AnsiColor::Cyan.on_default())
)]
pub(crate) struct CliOption {
    #[arg(long)]
    pub skill: bool,

    /// Batch mode: run --startup commands, then quit.
    /// No implicit `continue`; use `continue` or `step N` in --startup to execute the program.
    #[arg(long)]
    pub batch: bool,

    #[command(flatten)]
    pub debugger: DebuggerOption,
}

#[cfg(test)]
mod tests {
    use super::CliOption;
    use clap::{Parser, error::ErrorKind};

    #[test]
    fn monitoring_requires_batch_in_the_tui() {
        for flag in [
            "--max-commits",
            "--max-cycles",
            "--max-wall-ms",
            "--progress-ms",
            "--run-report",
        ] {
            let err = CliOption::try_parse_from(["remu_tui", "--node", flag, "1"]).unwrap_err();
            assert_eq!(err.kind(), ErrorKind::MissingRequiredArgument);
            assert!(err.to_string().contains("--batch"));
            CliOption::try_parse_from(["remu_tui", "--node", "--batch", flag, "1"]).unwrap();
        }
        CliOption::try_parse_from(["remu_tui", "--node"]).unwrap();
    }
}
