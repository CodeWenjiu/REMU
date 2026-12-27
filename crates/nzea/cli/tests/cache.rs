use nzea_test::{TempDir, run};
use std::{collections::HashSet, fs, path::Path, process::Command};

const CLI: &str = env!("CARGO_BIN_EXE_nzea_cli");

fn files(dir: &Path) -> HashSet<String> {
    let mut names = HashSet::new();
    for file in fs::read_to_string(dir.join("filelist.f")).unwrap().lines() {
        assert!(dir.join(file).is_file(), "missing {file}");
        assert!(names.insert(file.to_owned()), "duplicate {file}");
    }
    names
}

fn reject(args: &[&str], expected: &str) {
    let tmp = TempDir::new("cli_cache_reject");
    let output = Command::new(CLI)
        .args(args)
        .current_dir(tmp.path())
        .output()
        .unwrap();
    assert!(!output.status.success(), "accepted {args:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(expected),
        "missing {expected:?} in stderr:\n{stderr}"
    );
}

#[test]
fn custom_tile_sim_cache_configuration() {
    let tmp = TempDir::new("cli_cache_custom");
    run(
        CLI,
        &[
            "--target",
            "tile",
            "--icache",
            "2x2x8:random:registers",
            "--dcache",
            "4x2x16:nmru:registers:wb",
            "--outDir",
            "cache rtl",
        ],
        tmp.path(),
    );
    let dir = tmp.path().join("cache rtl");
    let list = files(&dir);
    assert!(list.contains("ICache.sv"));
    assert!(list.contains("DCache.sv"));
    let config: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.join("resolved-config.json")).unwrap()).unwrap();
    assert_eq!(config["icache"]["sets"], 2);
    assert_eq!(config["icache"]["ways"], 2);
    assert_eq!(config["icache"]["lineBytes"], 8);
    assert_eq!(config["icache"]["replacement"], "Random");
    assert_eq!(config["icache"]["writePolicy"], "WriteThrough");
    assert_eq!(config["dcache"]["sets"], 4);
    assert_eq!(config["dcache"]["ways"], 2);
    assert_eq!(config["dcache"]["lineBytes"], 16);
    assert_eq!(config["dcache"]["replacement"], "Nmru");
    assert_eq!(config["dcache"]["writePolicy"], "WriteBack");
}

#[test]
fn rejects_invalid_cache_options() {
    reject(
        &["--target", "tile", "--icache", "2x2x8:plru:1rw"],
        "not supported by the native cache",
    );
    reject(
        &["--target", "tile", "--icache", "2x2x8:plru:1r1w"],
        "not supported by the native cache",
    );
    reject(
        &["--target", "tile", "--icache", "3x2x8:plru:registers"],
        "power of two",
    );
    reject(
        &["--target", "tile", "--icache", "2x2x8:lru:registers"],
        "unknown replacement",
    );
    reject(
        &["--target", "tile", "--icache", "2x2x8:plru:registers:foo"],
        "unknown write policy",
    );
    reject(
        &["--target", "tile", "--icache", "2x2x8:plru"],
        "expected 'setsxwaysxlineBytes",
    );
    reject(
        &["--target", "tile", "--icache", "write-back"],
        "write-back is a data cache option",
    );
    reject(
        &[
            "--target",
            "tile",
            "--isa",
            "riscv64im",
            "--icache",
            "2x2x4:plru:registers",
        ],
        "bus word",
    );
    reject(
        &["--target", "tile", "--icache", "2048x2x8:plru:registers"],
        "safe limit",
    );
    reject(
        &[
            "--target",
            "tile",
            "--icache",
            "1024x64x1024:plru:registers",
        ],
        "safe limit",
    );
}
