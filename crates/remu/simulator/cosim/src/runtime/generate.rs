use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::Path;
use std::process::Command;

use remu_simulator::workspace_root;
use sha2::{Digest, Sha256};

use super::{
    cache::{hex, toolchain},
    run_silent,
};
use crate::RtlTarget;

fn rtl_generator() -> Command {
    let mut cmd = Command::new("cargo");
    cmd.current_dir(workspace_root())
        .args(["run", "--locked", "--quiet", "-p", "rtl_cli", "--"]);
    cmd
}

pub(super) fn fingerprint(target: &RtlTarget, isa: &str, args: &[String]) -> io::Result<String> {
    let mut hasher = toolchain(&["firtool"], &["CIRCT_INSTALL_PATH", "MLIR_INSTALL_PATH"])?;
    hasher.update(include_bytes!("generate.rs"));
    hash_generator_sources(&mut hasher, workspace_root())?;
    if let Some(dir) = target.subject_dir() {
        hasher.update(fs::read(workspace_root().join("subjects/assemble.nu"))?);
        hash_files(&mut hasher, &dir)?;
        let files = fs::read_to_string(dir.join("filelist.f"))?;
        for file in files
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            let path = dir.join(file);
            let bytes = fs::read(&path)
                .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
            hasher.update(Sha256::digest(bytes));
        }
    }
    for part in [target.as_str(), isa]
        .into_iter()
        .chain(args.iter().map(String::as_str))
    {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part.as_bytes());
    }
    Ok(hex(&hasher.finalize()))
}

fn hash_generator_sources(hasher: &mut Sha256, root: &Path) -> io::Result<()> {
    for file in [
        "Cargo.toml",
        "Cargo.lock",
        ".cargo/config.toml",
        "flake.lock",
        "flake.nix",
    ] {
        let path = root.join(file);
        let bytes = fs::read(&path)
            .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
        hasher.update(Sha256::digest(bytes));
    }
    for dir in [
        "crates/nzea",
        "crates/remu/macro",
        "crates/remu/proc_macro",
        "crates/rtl",
        "crates/remu/platform",
        "crates/remu/stat",
    ] {
        hash_source_tree(hasher, root, Path::new(dir))?;
    }
    Ok(())
}

fn hash_source_tree(hasher: &mut Sha256, root: &Path, dir: &Path) -> io::Result<()> {
    let path = root.join(dir);
    let mut entries: Vec<_> = fs::read_dir(&path)
        .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?
        .collect::<io::Result<_>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name();
        if name.to_str().is_some_and(|n| {
            matches!(
                n,
                ".git" | "target" | "out" | "build" | "tests" | "benches" | ".direnv" | ".sccache"
            )
        }) {
            continue;
        }
        // `DirEntry::file_type` does not follow symlinks. `.direnv/flake-inputs`
        // links into the Nix store; following it turns this walk into a
        // multi-gigabyte traversal.
        let file_type = entry.file_type()?;
        let path = dir.join(&name);
        if file_type.is_dir() {
            hash_source_tree(hasher, root, &path)?;
        } else if file_type.is_file()
            && (name == "Cargo.toml"
                || matches!(
                    path.extension().and_then(OsStr::to_str),
                    Some("rs" | "sv" | "svh" | "v" | "vh" | "nu")
                ))
        {
            hasher.update(path.as_os_str().as_encoded_bytes());
            hasher.update(Sha256::digest(fs::read(entry.path())?));
        }
    }
    Ok(())
}

fn hash_files(hasher: &mut Sha256, dir: &Path) -> io::Result<()> {
    let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<io::Result<_>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        if entry.file_type()?.is_file() {
            hasher.update(Sha256::digest(entry.file_name().as_encoded_bytes()));
            hasher.update(Sha256::digest(fs::read(entry.path())?));
        }
    }
    Ok(())
}

pub(super) fn digest(dir: &Path) -> io::Result<String> {
    let mut hash = Sha256::new();
    hash_files(&mut hash, &dir.join("verilog"))?;
    Ok(hex(&hash.finalize()))
}

pub(super) fn emit(
    target: &RtlTarget,
    isa_str: &str,
    args: &[String],
    dir: &Path,
) -> Result<(), String> {
    let t = target.as_str();
    let vlog = dir.join("verilog");
    if vlog.exists() {
        fs::remove_dir_all(&vlog).map_err(|e| e.to_string())?;
    }
    let spinner = nanospinner::Spinner::new(format!("generating Verilog {t}:{isa_str}...")).start();
    match target.subject() {
        Some(subject) => {
            if subject.isa != isa_str {
                return Err(format!(
                    "subject {} is built for {}, not {isa_str}",
                    subject.name, subject.isa
                ));
            }
            let shared = dir.join("subject-rtl");
            if shared.exists() {
                fs::remove_dir_all(&shared).map_err(|e| e.to_string())?;
            }
            run_silent(
                rtl_generator()
                    .args(["--target", "subject", "--out-dir"])
                    .arg(&shared),
                "rtl_cli subject",
            )?;
            let mut assemble = Command::new("nu");
            assemble
                .current_dir(workspace_root())
                .args(["--no-config-file", "subjects/assemble.nu", &subject.name])
                .arg(shared)
                .arg(&vlog);
            run_silent(&mut assemble, &format!("assemble {}", subject.name))?;
        }
        None => {
            let mut dump = rtl_generator();
            dump.args([
                "--target",
                t,
                "--isa",
                isa_str,
                "--flow",
                "verilator",
                "--out-dir",
            ])
            .arg(&vlog)
            .args(args);
            run_silent(&mut dump, &format!("rtl_cli {t}:{isa_str}"))?;
        }
    }
    spinner.stop();
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::env;

    #[test]
    fn generator_fingerprint_tracks_rtl_inputs_across_checkouts() {
        let root = env::temp_dir().join(format!("remu-cosim-cargo-{}", std::process::id()));
        for dir in [
            "rtl/cli/src",
            "rtl/cli/tests",
            "rtl/config/src",
            "remu/platform/src",
            "remu/stat/src",
            "nzea/dsl",
            "remu/macro",
            "remu/proc_macro/src/nzea",
            "pulse",
            "remu/tui",
        ] {
            fs::create_dir_all(root.join("crates").join(dir)).unwrap();
        }
        fs::create_dir_all(root.join(".cargo")).unwrap();
        for file in [
            "Cargo.toml",
            "Cargo.lock",
            ".cargo/config.toml",
            "flake.lock",
            "flake.nix",
        ] {
            fs::write(root.join(file), "").unwrap();
        }
        let fingerprint = |dir: &Path| {
            let mut hasher = Sha256::new();
            hash_generator_sources(&mut hasher, dir).unwrap();
            hasher.finalize()
        };
        for file in [
            "crates/rtl/cli/src/main.rs",
            "crates/rtl/config/src/lib.rs",
            "crates/remu/platform/src/lib.rs",
            "crates/remu/stat/src/lib.rs",
            "crates/rtl/cli/Cargo.toml",
            "crates/rtl/cli/src/dpi.sv",
            "crates/nzea/dsl/lib.rs",
            "crates/remu/macro/lib.rs",
            "crates/remu/proc_macro/src/nzea/mod.rs",
            "Cargo.lock",
        ] {
            fs::write(root.join(file), "original").unwrap();
            let before = fingerprint(&root);
            fs::write(root.join(file), "changed").unwrap();
            assert_ne!(before, fingerprint(&root), "{file}");
        }
        let before = fingerprint(&root);
        fs::write(root.join("crates/rtl/cli/tests/dump.rs"), "test").unwrap();
        fs::write(root.join("crates/pulse/main.rs"), "unrelated").unwrap();
        fs::write(root.join("crates/remu/tui/main.rs"), "unrelated").unwrap();
        let moved = root.with_extension("moved");
        fs::rename(&root, &moved).unwrap();
        assert_eq!(before, fingerprint(&moved));
        fs::remove_dir_all(moved).unwrap();
    }

    #[test]
    fn digest_tracks_design_files_and_metadata() {
        let root = env::temp_dir().join(format!("remu-cosim-rtl-{}", std::process::id()));
        let rtl = root.join("verilog");
        fs::create_dir_all(&rtl).unwrap();
        for file in ["Core.sv", "filelist.f", "Core.stats.toml", "trace.json"] {
            fs::write(rtl.join(file), "original").unwrap();
            let before = digest(&root).unwrap();
            fs::write(rtl.join(file), "changed").unwrap();
            assert_ne!(before, digest(&root).unwrap());
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn hash_ignores_symlinked_directories() {
        use std::os::unix::fs::symlink;

        let base = std::env::temp_dir().join(format!("remu-cosim-hash-{}", std::process::id()));
        let root = base.join("root");
        let outside = base.join("outside");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(root.join("src/a.rs"), b"struct A;").unwrap();
        fs::write(outside.join("b.rs"), b"struct B;").unwrap();
        symlink(&outside, root.join("link")).unwrap();

        let mut before = Sha256::new();
        hash_source_tree(&mut before, &root, Path::new("")).unwrap();

        fs::write(outside.join("b.rs"), b"struct C;").unwrap();
        let mut after = Sha256::new();
        hash_source_tree(&mut after, &root, Path::new("")).unwrap();

        let original = before.finalize();
        assert_eq!(original, after.finalize());
        fs::write(root.join("src/a.rs"), b"struct D;").unwrap();
        let mut changed = Sha256::new();
        hash_source_tree(&mut changed, &root, Path::new("")).unwrap();
        assert_ne!(original, changed.finalize());
        fs::remove_dir_all(&base).unwrap();
    }
}
