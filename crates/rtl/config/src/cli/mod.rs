remu_macro::mod_prv!(policy);

use clap::{CommandFactory, FromArgMatches, Parser, ValueEnum, parser::ValueSource};
use remu_macro::require;
use std::io;

pub use policy::{IntegerArgs, PolicyArgs, Profile};

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum DesignTarget {
    Core,
    Tile,
    Subject,
    Fpga,
}

#[derive(Parser, Default)]
pub struct DesignOptions {
    #[arg(long, value_parser = ["yosys", "fpga"])]
    pub platform: Option<String>,
    #[arg(long, alias = "clockHz")]
    pub clock_hz: Option<u32>,
    #[arg(long, alias = "keepPorts", action = clap::ArgAction::Set, num_args = 0..=1, require_equals = true,
        default_missing_value = "true", default_value_t = false,
        help = "Retain internal ports for hierarchical RTL testbenches")]
    pub keep_ports: bool,
    #[command(flatten)]
    pub policy: PolicyArgs,
    #[arg(long, value_name = "none|baseline|SxWxB:replacement:registers")]
    pub icache: Option<String>,
    #[arg(
        long,
        value_name = "none|baseline|write-back|SxWxB:replacement:registers[:wt|wb]"
    )]
    pub dcache: Option<String>,
    #[arg(long, action = clap::ArgAction::Set)]
    pub tcm: Option<bool>,
}

impl DesignOptions {
    pub fn validate_target(&self, target: Option<DesignTarget>) -> io::Result<()> {
        if target != Some(DesignTarget::Tile) {
            require_unset(
                &[
                    ("--icache", self.icache.is_some()),
                    ("--dcache", self.dcache.is_some()),
                    ("--tcm", self.tcm.is_some()),
                ],
                "--target tile",
            )?;
        }
        Ok(())
    }

    /// Parse key/value overrides with the same grammar as the standalone generator.
    /// Canonical names and declaration order make the result stable for cache keys.
    pub fn arguments<'a>(
        target: DesignTarget,
        options: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<Vec<String>, String> {
        let mut command = Self::command()
            .name("rtl_cli")
            .disable_help_flag(true)
            .no_binary_name(true);
        let mut matches = command
            .try_get_matches_from_mut(
                options
                    .into_iter()
                    .map(|(key, value)| format!("--{key}={value}")),
            )
            .map_err(|e| e.to_string())?;
        let mut args = Vec::new();
        for arg in command.get_arguments() {
            let id = arg.get_id().as_str();
            if matches.value_source(id) == Some(ValueSource::CommandLine) {
                let name = arg.get_long().expect("design options use long names");
                if let Some(values) = matches.get_raw(id) {
                    args.extend(
                        values.map(|value| format!("--{name}={}", value.to_string_lossy())),
                    );
                }
            }
        }
        let design = Self::from_arg_matches_mut(&mut matches).map_err(|e| e.to_string())?;
        design
            .validate_target(Some(target))
            .map_err(|e| e.to_string())?;
        Ok(args)
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

pub fn require_unset(options: &[(&str, bool)], requirement: &str) -> io::Result<()> {
    for &(flag, supplied) in options {
        require!(!supplied, invalid(format!("{flag} requires {requirement}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_aliases_flags_and_order() {
        let options = DesignOptions::arguments(
            DesignTarget::Core,
            [
                ("lsqDepth", "8"),
                ("keep-ports", "true"),
                ("profile", "ipc"),
            ],
        )
        .unwrap();
        let same = DesignOptions::arguments(
            DesignTarget::Core,
            [
                ("profile", "ipc"),
                ("keep-ports", "true"),
                ("cq-depth", "8"),
            ],
        )
        .unwrap();
        assert_eq!(options, same);
        let parsed = DesignOptions::try_parse_from(
            ["rtl_cli"]
                .into_iter()
                .chain(options.iter().map(String::as_str)),
        )
        .unwrap();
        assert_eq!(parsed.policy.profile, Some(Profile::Ipc));
        assert!(parsed.keep_ports);
        assert_eq!(parsed.policy.cq_depth, Some(8));
        assert!(
            DesignOptions::try_parse_from(["rtl_cli", "--keep-ports"])
                .unwrap()
                .keep_ports
        );
    }

    #[test]
    fn reject_invalid_or_inapplicable_options() {
        for pair in [
            ("icache", "none"),
            ("board", "lxb_artix7"),
            ("keep-ports", "yes"),
            ("alu", "invalid"),
            ("profile", "turbo"),
            ("clock-hz", "NaN"),
            ("out-dir", "elsewhere"),
            ("unknown", "on"),
        ] {
            assert!(
                DesignOptions::arguments(DesignTarget::Core, [pair]).is_err(),
                "{pair:?}"
            );
        }
        assert!(
            DesignOptions::arguments(DesignTarget::Core, [("cq-depth", "4"), ("lsq-depth", "8")])
                .is_err()
        );
        assert!(
            DesignOptions::arguments(DesignTarget::Tile, [("icache", "none"), ("tcm", "false")])
                .is_ok()
        );
    }
}
