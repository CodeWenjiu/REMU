//! `build.rs` entry point: resolve the model declared by the app's
//! `[package.metadata.remu] env.REMU_ARM_MODEL` (or the `REMU_ARM_MODEL`
//! environment variable when set — xtask exports it for `just run-app`), then
//! generate `$OUT_DIR/kinematics.rs`.
//!
//! On failure the generated file carries a `compile_error!` so the reason
//! surfaces at the app's `include!` site instead of a bare build-script panic.

use std::fs;
use std::path::{Path, PathBuf};

pub fn run() {
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR");

    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-env-changed=MUJOCO_MENAGERIE_DIR");
    println!("cargo:rerun-if-env-changed=REMU_ARM_MODEL");

    let content = match generate(Path::new(&manifest_dir)) {
        Ok((content, files)) => {
            for file in files {
                println!("cargo:rerun-if-changed={}", file.display());
            }
            content
        }
        Err(e) => {
            println!("cargo:warning=mjcf: {e}");
            format!("compile_error!({:?});\n", format!("mjcf: {e}"))
        }
    };
    let out = Path::new(&out_dir).join("kinematics.rs");
    fs::write(&out, content).unwrap_or_else(|e| panic!("write {}: {e}", out.display()));
}

fn generate(manifest_dir: &Path) -> Result<(String, Vec<PathBuf>), String> {
    // `REMU_ARM_MODEL` (set by xtask) wins over the manifest declaration.
    let (path, source) = match std::env::var("REMU_ARM_MODEL") {
        Ok(p) if !p.is_empty() => (PathBuf::from(&p), p),
        _ => {
            let declared = declared_model(manifest_dir)?;
            let expanded = expand_env(&declared)?;
            (PathBuf::from(&expanded), expanded)
        }
    };
    println!("cargo:rerun-if-changed={}", path.display());

    let loaded = crate::parse::load_file(&path)?;
    let model = crate::extract::extract(&loaded.root)?;
    Ok((crate::emit::emit(&model, &source), loaded.files))
}

fn declared_model(manifest_dir: &Path) -> Result<String, String> {
    let path = manifest_dir.join("Cargo.toml");
    let text =
        fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let doc: toml::Table = text
        .parse()
        .map_err(|e| format!("cannot parse {}: {e}", path.display()))?;
    doc.get("package")
        .and_then(|p| p.get("metadata"))
        .and_then(|m| m.get("remu"))
        .and_then(|r| r.get("env"))
        .and_then(|e| e.get("REMU_ARM_MODEL"))
        .and_then(|v| v.as_str())
        .map(str::to_owned)
        .ok_or_else(|| {
            "no `[package.metadata.remu] env.REMU_ARM_MODEL` declaration".to_owned()
        })
}

/// Expand `$NAME` / `${NAME}` from the build environment.
fn expand_env(value: &str) -> Result<String, String> {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let (name, consumed) = if let Some(braced) = after.strip_prefix('{') {
            let end = braced
                .find('}')
                .ok_or_else(|| format!("unterminated `${{...}}` in `{value}`"))?;
            (&braced[..end], end + 3)
        } else {
            let end = after
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(after.len());
            if end == 0 {
                out.push('$');
                rest = after;
                continue;
            }
            (&after[..end], end + 1)
        };
        let expanded = std::env::var(name).map_err(|_| {
            format!("environment variable `{name}` is not set (needed by `{value}`)")
        })?;
        out.push_str(&expanded);
        rest = &rest[at + consumed..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_model_env_from_the_manifest() {
        let dir = std::env::temp_dir().join(format!("mjcf_manifest_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"x\"\n[package.metadata.remu]\nenv = { REMU_ARM_MODEL = \"a/b.xml\" }\n",
        )
        .unwrap();
        assert_eq!(declared_model(&dir).unwrap(), "a/b.xml");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn expands_environment_references() {
        let path = std::env::var("PATH").unwrap();
        assert_eq!(expand_env("${PATH}/bin").unwrap(), format!("{path}/bin"));
        assert_eq!(expand_env("$PATH/bin").unwrap(), format!("{path}/bin"));
        assert_eq!(expand_env("plain/path.xml").unwrap(), "plain/path.xml");
    }

    #[test]
    fn rejects_unset_variables() {
        let err = expand_env("${REMU_MJCF_TEST_UNSET}").unwrap_err();
        assert!(err.contains("REMU_MJCF_TEST_UNSET"), "{err}");
    }
}
