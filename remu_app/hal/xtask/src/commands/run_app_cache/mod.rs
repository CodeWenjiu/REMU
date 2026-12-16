//! `bootstrap.nu` fingerprints the workspace before launching xtask. Without that
//! fingerprint (including direct `xtask print` calls), always defer to Cargo.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::util::shell_escape;

pub(super) struct RunAppCache {
    inputs: String,
    by_target: BTreeMap<PathBuf, Vec<String>>,
}

impl RunAppCache {
    pub(super) fn new() -> Self {
        Self {
            inputs: std::env::var("REMU_BUILD_INPUTS").unwrap_or_default(),
            by_target: BTreeMap::new(),
        }
    }

    pub(super) fn node_elf(
        &mut self,
        node: usize,
        elf_path: &str,
        command: &str,
        target: &str,
        app_env: &[(String, String)],
    ) -> Result<String, String> {
        let elf = Path::new(elf_path);
        let snapshot = format!("{elf_path}.node{node}");
        // Custom targets and external model includes can escape the scanned tree.
        let external = target.ends_with(".json")
            || app_env
                .iter()
                .any(|(name, value)| value.contains('$') || std::env::var_os(name).is_some());
        let inputs = if external { "" } else { &self.inputs };
        let job = cached_build(inputs, &snapshot, command, || {
            let asm = shell_escape(elf.with_extension("asm").to_str().expect("utf-8"));
            let src = shell_escape(elf_path);
            let dst = shell_escape(&snapshot);
            format!(
                "if not (try {{ ^test -s {asm} -a '!' {src} -nt {asm}; true }} catch {{ false }}) {{\n\
                    try {{ ^rust-objdump -d {src} out> {asm} }} catch {{ rm -f {asm} }}\n\
                 }}\ncp -f {src} {dst}"
            )
        });
        if let Some(job) = job {
            // Builds sharing a target can overwrite the same ELF with different app arguments.
            let dir = elf.parent().ok_or("missing ELF directory")?;
            self.by_target.entry(dir.to_owned()).or_default().push(job);
        }
        Ok(snapshot)
    }

    pub(super) fn build_script(self, tui: &str, command: &str) -> String {
        let host = cached_build(&self.inputs, tui, command, String::new);
        let targets = self.by_target.into_values().map(|steps| steps.join("\n"));
        parallel_builds(host.into_iter().chain(targets))
    }
}

fn cached_build(
    inputs: &str,
    output: &str,
    command: &str,
    after_build: impl FnOnce() -> String,
) -> Option<String> {
    let stamp = format!("{output}.build");
    let key = build_key(inputs, command);
    if is_fresh(Path::new(output), Path::new(&stamp), &key) {
        return None;
    }
    let stamp = shell_escape(&stamp);
    let after = after_build();
    Some(format!(
        "rm -f {stamp}\n{command}\n{after}\n'{key}' | save --raw --force {stamp}"
    ))
}

fn build_key(inputs: &str, command: &str) -> String {
    if inputs.is_empty() {
        return String::new();
    }
    let mut hash = DefaultHasher::new();
    inputs.hash(&mut hash);
    command.hash(&mut hash);
    for name in ["REMU_APP_ARGS", "REMU_BACKEND"] {
        std::env::var_os(name).hash(&mut hash);
    }
    format!("{:016x}", hash.finish())
}

fn is_fresh(output: &Path, stamp: &Path, key: &str) -> bool {
    if key.is_empty() || !std::fs::read_to_string(stamp).is_ok_and(|s| s.trim() == key) {
        return false;
    }
    let (Ok(file), Ok(built)) = (output.metadata(), stamp.metadata()) else {
        return false;
    };
    file.is_file()
        && file.len() != 0
        && (file.ctime(), file.ctime_nsec()) <= (built.mtime(), built.mtime_nsec())
}

fn parallel_builds(jobs: impl Iterator<Item = String>) -> String {
    let jobs = jobs
        .map(|job| format!("{{||\n{job}\n}}"))
        .collect::<Vec<_>>();
    if jobs.is_empty() {
        return String::new();
    }
    let scheduler = include_str!("parallel.nu");
    format!("{scheduler}\nrun-builds [\n{}\n]\n", jobs.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_parallel_build_never_launches_the_runner() {
        let script = parallel_builds(["^false\nprint stale".into(), "^true".into()].into_iter());
        let result = std::process::Command::new("nu")
            .args([
                "--no-config-file",
                "--commands",
                &format!("{script}\nprint launched"),
            ])
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(1));
        assert!(result.stderr.is_empty(), "{:?}", result.stderr);
        assert!(result.stdout.is_empty());
    }

    #[test]
    fn changing_one_node_reuses_the_host_and_its_sibling() {
        let dir = std::env::temp_dir().join(format!("remu-xtask-plan-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let elf = dir.join("app");
        let tui = dir.join("tui");
        let plan = |second: &str| {
            let mut cache = RunAppCache {
                inputs: "workspace".into(),
                by_target: BTreeMap::new(),
            };
            for (node, command) in ["build-tx", second].into_iter().enumerate() {
                cache
                    .node_elf(node, elf.to_str().unwrap(), command, "riscv32i", &[])
                    .unwrap();
            }
            cache.build_script(tui.to_str().unwrap(), "build-host")
        };
        for (name, command) in [
            ("tui", "build-host"),
            ("app.node0", "build-tx"),
            ("app.node1", "build-rx"),
        ] {
            std::fs::write(dir.join(name), b"elf").unwrap();
            let stamp = dir.join(format!("{name}.build"));
            std::fs::write(stamp, build_key("workspace", command)).unwrap();
        }
        assert!(plan("build-rx").is_empty());
        let script = plan("build-other");
        assert!(script.contains("build-other"));
        assert!(!script.contains("build-tx"));
        assert!(!script.contains("build-host"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn snapshots_require_matching_build_options_and_an_elf() {
        let dir = std::env::temp_dir().join(format!("remu-xtask-snapshot-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let elf = dir.join("app.node0");
        let stamp = dir.join("app.node0.build");
        let command = "REMU_APP_ARGS=i2c:tx cargo build";
        let tx = build_key("source", command);
        let rx = build_key("source", "REMU_APP_ARGS=i2c:rx cargo build");
        std::fs::write(&elf, b"elf").unwrap();
        assert!(!is_fresh(&elf, &stamp, &tx));
        std::fs::write(&stamp, format!("{tx}\n")).unwrap();
        assert!(is_fresh(&elf, &stamp, &tx));
        assert!(!is_fresh(&elf, &stamp, &rx));
        assert!(!is_fresh(&elf, &stamp, &build_key("changed", command)));
        assert!(!is_fresh(&elf, &stamp, &build_key("", command)));
        std::fs::write(&elf, b"").unwrap();
        assert!(!is_fresh(&elf, &stamp, &tx));
        std::fs::remove_file(&elf).unwrap();
        assert!(!is_fresh(&elf, &stamp, &tx));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
