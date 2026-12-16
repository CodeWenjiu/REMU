use std::path::Path;

use remu_isa::isa::IsaSpec;
use std::str::FromStr;

use crate::isa_shorthand::{self, NamedExtension, ParsedAppShorthand};

pub(crate) const REMU_ISA_ENV: &str = "REMU_ISA";
/// When set (value ignored), `print run-remu` omits `--release` for **host** `cargo run -p remu_tui` only.
/// Embedded `remu_app_*` builds always use `--release` (see `print run-app` / `print build-app`).
pub(crate) const DEV_ENV: &str = "DEV";

#[inline]
pub(crate) fn dev_mode_from_env() -> bool {
    std::env::var(DEV_ENV).is_ok()
}

/// Host `remu_tui` only: `""` or `" --release"` for `cargo run -p remu_tui …`.
pub(crate) fn remu_tui_cargo_release_suffix(dev: bool) -> &'static str {
    if dev { "" } else { " --release" }
}

#[derive(Debug, Clone)]
pub(crate) struct CargoTarget {
    pub triple_or_json: String,
    pub needs_json_target_spec: bool,
    pub target_dir: &'static str,
    pub target_features: Option<&'static str>,
    pub remu_isa: Option<String>,
}

impl CargoTarget {
    fn plain(triple_or_json: String) -> Self {
        Self {
            needs_json_target_spec: triple_or_json.ends_with(".json"),
            triple_or_json,
            target_dir: "app",
            target_features: None,
            remu_isa: None,
        }
    }

    fn try_from_parsed(parsed: ParsedAppShorthand) -> Result<Self, String> {
        let base = parsed.base_prefix.as_str();
        let (cargo_base, target_features, target_dir, isa) =
            match (base, parsed.extensions.as_slice()) {
                ("riscv32imf", []) => ("riscv32im", "+f", "app_rv32imf", base.to_owned()),
                (_, []) => return Ok(Self::plain(expand_builtin(base))),
                ("riscv32i" | "riscv32im", [NamedExtension::Zve32xZvl128b]) => (
                    base,
                    "+zve32x,+zvl128b",
                    "app_zve32x",
                    format!("{base}_zve32x_zvl128b"),
                ),
                (_, [ext]) => {
                    return Err(format!(
                        "_{} is not supported with {base} in app shorthands",
                        ext.as_str()
                    ));
                }
                _ => return Err(format!("only one named extension is allowed for {base}")),
            };
        IsaSpec::from_str(&isa)
            .map_err(|e| format!("invalid ISA {isa:?} derived from app target: {e}"))?;
        Ok(Self {
            triple_or_json: expand_builtin(cargo_base),
            needs_json_target_spec: false,
            target_dir,
            target_features: Some(target_features),
            remu_isa: Some(isa),
        })
    }
}

pub(crate) fn merge_cargo_target_rustflags(env_key: &str, fragment: &str) -> String {
    match std::env::var(env_key) {
        Ok(s) if !s.trim().is_empty() => format!("{s} {fragment}"),
        _ => fragment.to_string(),
    }
}

pub(crate) fn resolve_for_hal_dir(key: &str) -> Result<CargoTarget, String> {
    let shorthand = key.strip_suffix("-unknown-none-elf").unwrap_or(key);
    if key.ends_with(".json") || (key.contains('-') && shorthand != "riscv32imf") {
        return Ok(CargoTarget::plain(key.to_owned()));
    }
    if let Some(parsed) = isa_shorthand::parse_riscv_app_shorthand(shorthand)? {
        return CargoTarget::try_from_parsed(parsed);
    }
    Ok(CargoTarget::plain(expand_builtin(key)))
}

fn expand_builtin(target: &str) -> String {
    if target.contains('-') {
        target.to_string()
    } else {
        format!("{target}-unknown-none-elf")
    }
}

pub(crate) fn artifact_dir_name(cargo_target: &str) -> String {
    Path::new(cargo_target)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(cargo_target)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rv32imf_shares_the_cargo_triple_but_has_separate_artifacts() {
        let im = resolve_for_hal_dir("riscv32im").unwrap();
        assert_eq!(im.target_features, None);
        for key in ["riscv32imf", "riscv32imf-unknown-none-elf"] {
            let imf = resolve_for_hal_dir(key).unwrap();
            assert_eq!(imf.triple_or_json, im.triple_or_json);
            assert_ne!(imf.target_dir, im.target_dir);
            assert_eq!(imf.target_features, Some("+f"));
            assert_eq!(imf.remu_isa.as_deref(), Some("riscv32imf"));
        }
        assert!(resolve_for_hal_dir("riscv32imf_zve32x_zvl128b").is_err());
    }

    #[test]
    fn zve_shorthand_to_cargo_target() {
        let parsed = isa_shorthand::parse_riscv_app_shorthand("riscv32im_zve32x_zvl128b")
            .unwrap()
            .unwrap();
        let ct = CargoTarget::try_from_parsed(parsed).unwrap();
        assert_eq!(ct.triple_or_json, "riscv32im-unknown-none-elf");
        assert_eq!(ct.target_features, Some("+zve32x,+zvl128b"));
        assert_eq!(ct.target_dir, "app_zve32x");
        assert_eq!(ct.remu_isa.as_deref(), Some("riscv32im_zve32x_zvl128b"));
    }
}
