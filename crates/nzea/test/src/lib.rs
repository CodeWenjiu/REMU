use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use nzea_circt::Circuit;

pub struct TempDir(PathBuf);

impl TempDir {
    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "nzea_circt_{tag}_{}_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed),
            nanos
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn run(cmd: &str, args: &[&str], dir: &Path) -> String {
    let out = Command::new(cmd)
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap_or_else(|e| panic!("{cmd} is required in PATH: {e}"));
    assert!(
        out.status.success(),
        "{cmd} failed: {}\n{}\n{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

pub fn lower(design: &Circuit, name: &str) -> TempDir {
    assert!(design.verify());
    let bytecode = design.bytecode();
    assert!(!bytecode.is_empty());
    let dir = TempDir::new(name);
    fs::write(dir.0.join("design.mlirbc"), bytecode).unwrap();
    run(
        "firtool",
        &[
            "design.mlirbc",
            "-o",
            "design.sv",
            "--format=mlir",
            "--disable-all-randomization",
            "--lowering-options=disallowLocalVariables,disallowPackedArrays,noAlwaysComb",
        ],
        &dir.0,
    );
    let rtl = fs::read_to_string(dir.0.join("design.sv")).unwrap();
    assert!(
        rtl.contains(&format!("module {name}")),
        "missing module {name}:\n{rtl}"
    );
    dir
}

pub fn simulate(design: &Circuit, name: &str, tb: &str) {
    let dir = lower(design, name);
    fs::write(dir.0.join("tb.sv"), tb).unwrap();
    run(
        "iverilog",
        &["-g2012", "-s", "tb", "-o", "sim.vvp", "design.sv", "tb.sv"],
        &dir.0,
    );
    let out = run("vvp", &["sim.vvp"], &dir.0);
    assert!(out.contains("BEHAVIOR_PASS"), "missing pass marker:\n{out}");
}
