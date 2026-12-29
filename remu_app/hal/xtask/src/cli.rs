use std::collections::HashSet;
use std::path::PathBuf;

use clap::{Parser, Subcommand};

use crate::platform::Platform;

#[derive(Debug, Parser)]
#[command(
    name = "xtask",
    about = "Print Nushell programs for remu_hal (run from the workspace root)",
    version,
    propagate_version = true
)]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    Print(PrintCli),
}

#[derive(Debug, clap::Args)]
pub(crate) struct PrintCli {
    #[command(subcommand)]
    pub cmd: PrintCmd,
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckAppArgs {
    pub app: String,
    pub target: String,
}

#[derive(Debug, clap::Args)]
pub(crate) struct AppEnvArgs {
    pub app: String,
}

#[derive(Debug, Subcommand)]
pub(crate) enum PrintCmd {
    RunApp(RunAppArgs),
    BuildApp(BuildAppArgs),
    RunRemu(RunRemuArgs),
    CheckApp(CheckAppArgs),
    AppEnv(AppEnvArgs),
}

#[derive(Debug, clap::Args)]
pub(crate) struct BuildAppArgs {
    pub app: String,
    pub target: String,
    /// Target platform (remu, qemu, spike, host). Affects linker flags and features.
    #[arg(long = "platform", default_value = "remu")]
    pub platform: Platform,
}

#[derive(Debug, clap::Args)]
pub(crate) struct RunAppArgs {
    /// Everything after `print run-app`; parsed by [`RunAppInvocation`].
    #[arg(allow_hyphen_values = true, num_args = 1..)]
    pub raw: Vec<String>,
}

#[derive(Debug)]
pub(crate) struct RunAppInvocation {
    pub platform: Platform,
    pub dev: bool,
    pub batch: bool,
    pub apps: Vec<AppSpec>,
    pub cli_args: Vec<String>,
}

pub(crate) const DEFAULT_TARGET: &str = "riscv32i";

/// One CPU. `KEY=VALUE` arguments following the app name configure this CPU;
/// recipe flags only cover process-global concerns (runner, app args, dev,
/// batch).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AppSpec {
    pub name: String,
    pub target: Option<String>,
    pub backend: Option<String>,
    pub difftest: Option<String>,
    pub app_args: Option<String>,
    pub sim_opts: Vec<String>,
}

impl AppSpec {
    fn new(name: String) -> Self {
        Self {
            name,
            target: None,
            backend: None,
            difftest: None,
            app_args: None,
            sim_opts: Vec::new(),
        }
    }

    fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        if value.is_empty() {
            return Err(format!("`{key}` for app `{}` cannot be empty", self.name));
        }
        match key {
            "target" => {
                if self.target.replace(value.to_string()).is_some() {
                    return Err(format!("`target` specified twice for app `{}`", self.name));
                }
            }
            "backend" => {
                if self.backend.replace(value.to_string()).is_some() {
                    return Err(format!("`backend` specified twice for app `{}`", self.name));
                }
            }
            "difftest" => {
                if self.difftest.replace(value.to_string()).is_some() {
                    return Err(format!(
                        "`difftest` specified twice for app `{}`",
                        self.name
                    ));
                }
            }
            "app-args" => {
                if self.app_args.replace(value.to_string()).is_some() {
                    return Err(format!(
                        "`app-args` specified twice for app `{}`",
                        self.name
                    ));
                }
            }
            "sim-opt" => {
                let (opt_key, opt_value) = value.split_once('=').ok_or_else(|| {
                    format!("`sim-opt` for app `{}` expects KEY=VALUE", self.name)
                })?;
                if opt_key.is_empty() || opt_value.is_empty() {
                    return Err(format!(
                        "`sim-opt` for app `{}` expects KEY=VALUE",
                        self.name
                    ));
                }
                if self.sim_opts.iter().any(|opt| {
                    opt.split_once('=')
                        .is_some_and(|(existing, _)| existing == opt_key)
                }) {
                    return Err(format!(
                        "`sim-opt` key `{opt_key}` specified twice for app `{}`",
                        self.name
                    ));
                }
                self.sim_opts.push(value.to_string());
            }
            other => {
                return Err(format!(
                    "unknown key `{other}` for app `{}`; expected target, backend, difftest, app-args, sim-opt",
                    self.name
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn target(&self, default: &str) -> String {
        self.target.clone().unwrap_or_else(|| default.to_string())
    }
}

impl RunAppArgs {
    pub(crate) fn parse(&self) -> Result<RunAppInvocation, String> {
        let mut inv = RunAppInvocation {
            platform: Platform::Remu,
            dev: false,
            batch: false,
            apps: Vec::new(),
            cli_args: Vec::new(),
        };
        let mut in_cli = false;
        let mut seen = HashSet::new();
        let mut i = 0;
        while i < self.raw.len() {
            let arg = self.raw[i].as_str();
            if in_cli {
                inv.cli_args.push(self.raw[i].clone());
                i += 1;
                continue;
            }
            let (flag, inline) = match arg.split_once('=') {
                Some((flag, value)) if flag.starts_with("--") => (flag, Some(value)),
                _ => (arg, None),
            };
            match flag {
                "--" => in_cli = true,
                "--platform" => {
                    once(&mut seen, flag)?;
                    inv.platform = flag_value(&self.raw, &mut i, "--platform", inline)?.parse()?;
                }
                "--dev" => {
                    once(&mut seen, flag)?;
                    inv.dev = true;
                }
                "--batch" => {
                    once(&mut seen, flag)?;
                    inv.batch = true;
                }
                other if other.starts_with('-') => {
                    in_cli = true;
                    inv.cli_args.push(arg.to_string());
                }
                token if token.contains('=') => {
                    let (key, value) = token.split_once('=').expect("token contains '='");
                    let spec = inv.apps.last_mut().ok_or_else(|| {
                        format!("`{token}` must follow an app name (one app per CPU)")
                    })?;
                    spec.set(key, value)?;
                }
                app => inv.apps.push(AppSpec::new(app.to_string())),
            }
            i += 1;
        }
        if inv.apps.is_empty() {
            return Err("at least one app is required (one per node)".to_string());
        }
        Ok(inv)
    }
}

impl RunAppInvocation {
    /// The user's remu_tui args plus the `--batch` convenience.
    pub(crate) fn forwarded_cli_args(&self) -> Vec<String> {
        let mut out = self.cli_args.clone();
        if self.batch {
            out.extend(["--batch", "--startup", "continue", "all"].map(String::from));
        }
        out
    }
}

fn once<'a>(seen: &mut HashSet<&'a str>, flag: &'a str) -> Result<(), String> {
    if seen.insert(flag) {
        Ok(())
    } else {
        Err(format!("{flag} cannot be used multiple times"))
    }
}

fn flag_value(
    raw: &[String],
    i: &mut usize,
    flag: &str,
    inline: Option<&str>,
) -> Result<String, String> {
    match inline {
        Some(value) => Ok(value.to_string()),
        None => take_value(raw, i, flag),
    }
}

fn take_value(raw: &[String], i: &mut usize, flag: &str) -> Result<String, String> {
    *i += 1;
    raw.get(*i)
        .cloned()
        .ok_or_else(|| format!("{flag} needs a value"))
}

#[derive(Debug, clap::Args)]
pub(crate) struct RunRemuArgs {
    pub elf_path: PathBuf,
    /// Extra args forwarded to remu_tui (already tokenized by caller).
    #[arg(last = true)]
    pub remu_tui_args: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(raw: &[&str]) -> Result<RunAppInvocation, String> {
        RunAppArgs {
            raw: raw.iter().map(|s| s.to_string()).collect(),
        }
        .parse()
    }

    #[test]
    fn parses_global_flags_in_any_position_and_both_forms() {
        let inv = parse(&[
            "hello",
            "target=riscv32im",
            "--platform",
            "host",
            "--batch",
        ])
        .unwrap();

        assert_eq!(inv.apps[0].target.as_deref(), Some("riscv32im"));
        assert_eq!(inv.platform, Platform::Host);
        assert!(inv.batch);
        assert!(!inv.dev);
        assert_eq!(inv.apps.len(), 1);
        assert_eq!(inv.apps[0].name, "hello");
    }

    #[test]
    fn app_spec_carries_per_cpu_config() {
        let inv = parse(&[
            "microbench",
            "target=riscv32im",
            "backend=cosim",
            "difftest=remu",
            "app-args=test",
            "sim-opt=watchdog=3x5",
            "hello_world",
        ])
        .unwrap();

        let spec = &inv.apps[0];
        assert_eq!(spec.name, "microbench");
        assert_eq!(spec.target.as_deref(), Some("riscv32im"));
        assert_eq!(spec.backend.as_deref(), Some("cosim"));
        assert_eq!(spec.difftest.as_deref(), Some("remu"));
        assert_eq!(spec.app_args.as_deref(), Some("test"));
        assert_eq!(spec.sim_opts, vec!["watchdog=3x5".to_string()]);
        assert_eq!(inv.apps[1].name, "hello_world");
        assert!(inv.apps[1].target.is_none());
        assert_eq!(inv.apps[1].target(DEFAULT_TARGET), DEFAULT_TARGET);
    }

    #[test]
    fn app_spec_rejects_bad_entries() {
        assert!(parse(&["app", "bogus=1"]).is_err());
        assert!(parse(&["app", "backend="]).is_err());
        assert!(parse(&["app", "target="]).is_err());
        assert!(parse(&["app", "sim-opt=watchdog"]).is_err());
        assert!(parse(&["app", "sim-opt=watchdog=1", "sim-opt=watchdog=2"]).is_err());
        assert!(parse(&["app", "app-args="]).is_err());
        assert!(parse(&["target=riscv32i"]).is_err());
    }

    #[test]
    fn splits_remu_tui_args_after_the_first_unknown_flag() {
        let inv = parse(&["hello", "--", "--isa", "riscv32i"]).unwrap();

        assert_eq!(inv.apps[0].name, "hello");
        assert_eq!(
            inv.cli_args,
            vec!["--isa".to_string(), "riscv32i".to_string()]
        );
    }

    #[test]
    fn requires_an_app() {
        assert!(parse(&["--platform", "host"]).is_err());
    }

    #[test]
    fn rejects_duplicate_global_flags() {
        assert!(parse(&["hello", "--platform", "host", "--platform", "qemu"]).is_err());
    }
}
