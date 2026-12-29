use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clap::{CommandFactory, FromArgMatches, Parser};
use pulse_nzea::NzeaTrace;
use pulse_wave::{Pulse, Resolver, WaveError};

use crate::command::{Command, Compare, PulseCommand};
use crate::skill::SKILL_MARKDOWN;

/// Parse process arguments, exiting with clap's message plus the quoting tip on
/// error: the binary uses this instead of `Parser::parse` so that a mistyped
/// batch line points at the quoting rule rather than only at the stray token
/// clap found.
pub(crate) fn parse_args() -> PulseCommand {
    match PulseCommand::try_parse() {
        Ok(cli) => cli,
        Err(e) => hint_quoting(e).exit(),
    }
}

/// Add a quoting tip to clap's "unexpected argument" errors: expressions and
/// signal lists are single arguments, so an unquoted `&&`, `||` or `>` arrives
/// as a stray token and clap can only report that the argument is unexpected.
fn hint_quoting(err: clap::Error) -> clap::Error {
    use clap::error::{ContextKind, ContextValue, ErrorKind};
    if !matches!(
        err.kind(),
        ErrorKind::UnknownArgument | ErrorKind::TooManyValues
    ) {
        return err;
    }
    let mut err = err;
    err.insert(
        ContextKind::Suggested,
        ContextValue::StyledStrs(vec![
            "expressions are single arguments: quote anything containing spaces or shell \
             operators, e.g. --eval 'fire && !stall'"
                .into(),
        ]),
    );
    err
}

pub(crate) fn diff(json: bool, compare: &Compare) -> Result<(), WaveError> {
    let a = compare
        .trace_a
        .as_deref()
        .map(NzeaTrace::read)
        .transpose()?;
    let b = compare
        .trace_b
        .as_deref()
        .map(NzeaTrace::read)
        .transpose()?;
    pulse_wave::diff(
        json,
        &compare.args,
        a.as_ref().map(|t| t as &dyn Resolver),
        b.as_ref().map(|t| t as &dyn Resolver),
        compare.module.as_deref(),
    )
}

pub(crate) struct Session {
    wave: Pulse,
    loaded: Option<(PathBuf, Arc<dyn Resolver>)>,
    json: bool,
    reading_stdin: bool,
}

impl Session {
    pub(crate) fn open(path: &Path, json: bool) -> Result<Self, WaveError> {
        Ok(Self {
            wave: Pulse::from_waveform(pulse_wave::load_waveform(path)?),
            loaded: None,
            json,
            reading_stdin: false,
        })
    }

    fn select(&mut self, path: Option<&Path>) -> Result<&mut Pulse, WaveError> {
        let resolver = if let Some(path) = path {
            if self.loaded.as_ref().is_none_or(|(prev, _)| prev != path) {
                self.loaded = Some((path.to_owned(), Arc::new(NzeaTrace::read(path)?)));
            }
            self.loaded.as_ref().map(|(_, resolver)| resolver.clone())
        } else {
            None
        };
        self.wave.set_resolver(resolver);
        Ok(&mut self.wave)
    }

    pub(crate) fn run(&mut self, cmd: Command) -> Result<(), WaveError> {
        self.wave.set_json(self.json);
        match cmd {
            Command::Info => self.wave.info(),
            Command::Scope(args) => self.wave.list_scopes(
                args.depth,
                args.filter.as_deref(),
                args.flat,
                args.root.as_deref(),
            ),
            Command::Signal(args) => self.wave.signal(&args.scope),
            Command::Value(args) => self
                .select(args.trace.as_deref())?
                .value(args.args, args.module.as_deref()),
            Command::Plot(args) => self
                .select(args.trace.as_deref())?
                .plot(args.args, args.module.as_deref()),
            Command::Diff(args) => diff(self.json, &args),
            Command::Property(args) => self
                .select(args.trace.as_deref())?
                .property(args.args, args.module.as_deref()),
            Command::Batch(args) => {
                let ok = if args.script == "-" {
                    if self.reading_stdin {
                        return Err(WaveError::Parse("batch is already reading stdin".into()));
                    }
                    self.reading_stdin = true;
                    let result = self.batch_reader(io::stdin().lock(), args.keep_going);
                    self.reading_stdin = false;
                    result?
                } else {
                    self.batch(&std::fs::read_to_string(args.script)?, args.keep_going)?
                };
                if !ok {
                    return Err(WaveError::BatchFailed);
                }
                Ok(())
            }
            Command::Skill => {
                print!("{}", SKILL_MARKDOWN);
                Ok(())
            }
        }
    }

    /// Execute one command per script line, all on this instance: the waveform
    /// is loaded once and every signal stays in the cache, so repeated queries
    /// cost a fraction of the first.
    ///
    /// Command syntax is identical to the CLI (quotes group words); `--wave`
    /// is session-level and must not appear in lines. Inline `--json` is
    /// accepted and overrides the output format for that line only. Command
    /// echo goes to stderr so stdout stays pure output (NDJSON under
    /// `--json`).
    fn batch(&mut self, script: &str, keep_going: bool) -> Result<bool, WaveError> {
        self.batch_reader(script.as_bytes(), keep_going)
    }

    fn batch_reader(&mut self, reader: impl BufRead, keep_going: bool) -> Result<bool, WaveError> {
        let mut ok = true;
        let mut command = PulseCommand::command().no_binary_name(true);
        for (lineno, raw) in reader.lines().enumerate() {
            let raw = raw?;
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            eprintln!("> {line}");
            let tokens = match split_command(line) {
                Ok(t) => t,
                Err(e) => {
                    eprintln!("line {}: {e}", lineno + 1);
                    ok = false;
                    if !keep_going {
                        break;
                    }
                    continue;
                }
            };
            // Lines carry a full subcommand invocation, so parse with the
            // top-level command.
            let matches = match command.try_get_matches_from_mut(&tokens) {
                Ok(m) => m,
                Err(e) => {
                    eprintln!("line {}", lineno + 1);
                    eprintln!("{}", hint_quoting(e));
                    ok = false;
                    if !keep_going {
                        break;
                    }
                    continue;
                }
            };
            let cli = match PulseCommand::from_arg_matches(&matches) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("line {}: {}", lineno + 1, hint_quoting(e));
                    ok = false;
                    if !keep_going {
                        break;
                    }
                    continue;
                }
            };
            // Reject --wave only when the line spells it out: the session
            // value may legitimately arrive via the NZEA_TRACE_FST env var.
            let wave_inline = matches!(
                matches.value_source("wave"),
                Some(clap::parser::ValueSource::CommandLine)
            );
            if wave_inline {
                eprintln!(
                    "line {}: --wave is session-level (pass it to `pulse batch`, not per line)",
                    lineno + 1
                );
                ok = false;
                if !keep_going {
                    break;
                }
                continue;
            }
            let line_json = matches!(
                matches.value_source("json"),
                Some(clap::parser::ValueSource::CommandLine)
            );
            let cmd = cli.command;
            let session_json = self.json;
            if line_json {
                self.json = true;
            }
            let r = self.run(cmd);
            if line_json {
                self.json = session_json;
            }
            io::stdout().flush()?;
            if let Err(e) = r {
                eprintln!("line {}: {e}", lineno + 1);
                ok = false;
                if !keep_going {
                    break;
                }
            }
        }
        Ok(ok)
    }
}

/// Split one script line into command tokens: whitespace separates words,
/// single/double quotes group words (quote chars consumed, contents kept
/// verbatim; no escape processing).
fn split_command(line: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\'' || c == '\"' {
            in_word = true;
            let mut closed = false;
            for c2 in chars.by_ref() {
                if c2 == c {
                    closed = true;
                    break;
                }
                cur.push(c2);
            }
            if !closed {
                return Err("unterminated quote".into());
            }
        } else if c.is_whitespace() {
            if in_word {
                out.push(std::mem::take(&mut cur));
                in_word = false;
            }
        } else {
            cur.push(c);
            in_word = true;
        }
    }
    if in_word {
        out.push(cur);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::split_command;

    #[test]
    fn splits_plain_words() {
        assert_eq!(
            split_command("property --count").unwrap(),
            ["property", "--count"]
        );
    }

    #[test]
    fn quotes_group_words_verbatim() {
        assert_eq!(
            split_command("--at 'match(a && b)' --sample \"pc == 0x10\"").unwrap(),
            ["--at", "match(a && b)", "--sample", "pc == 0x10"]
        );
    }

    #[test]
    fn quotes_can_be_adjacent_to_words() {
        assert_eq!(split_command("a'b'c").unwrap(), ["abc"]);
    }

    #[test]
    fn empty_line_yields_no_tokens() {
        assert_eq!(split_command("  ").unwrap(), Vec::<String>::new());
    }

    #[test]
    fn unterminated_quote_errors() {
        assert!(split_command("--at 'oops").is_err());
    }

    #[test]
    fn multiple_quoted_ranges() {
        assert_eq!(
            split_command("--at '100,200' --at '300'").unwrap(),
            ["--at", "100,200", "--at", "300"]
        );
    }
}
