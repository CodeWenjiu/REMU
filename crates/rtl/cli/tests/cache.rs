use nzea_test::{TempDir, run};
use std::{collections::HashSet, fs, path::Path, process::Command};

const CLI: &str = env!("CARGO_BIN_EXE_rtl_cli");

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
    assert!(!stderr.contains("panicked"), "{stderr}");
    assert!(
        stderr.contains(expected),
        "missing {expected:?} in stderr:\n{stderr}"
    );
}

#[test]
fn cache_hardware_constraints_and_cli_budgets_have_distinct_errors() {
    for (flag, token, expected) in [
        (
            "--icache",
            "write-back",
            "write-back is a data cache option",
        ),
        (
            "--dcache",
            "2x131072x4:nmru:registers",
            "--dcache: nmru replacement needs ways <= 65536",
        ),
        (
            "--dcache",
            "2x65536x4:nmru:registers",
            "--dcache: ways 65536 exceeds the safe limit of 64",
        ),
        (
            "--icache",
            "1024x64x32:plru:registers",
            "--icache: cache size 2097152 bytes exceeds the safe limit",
        ),
    ] {
        reject(&["--target", "tile", flag, token], expected);
    }
}

#[test]
fn tile_defaults_to_read_only_and_write_through_caches() {
    let tmp = TempDir::new("cli_cache_baseline");
    run(CLI, &["--target", "tile", "--out-dir", "rtl"], tmp.path());
    let config: serde_json::Value =
        serde_json::from_slice(&fs::read(tmp.path().join("rtl/resolved-config.json")).unwrap())
            .unwrap();
    assert_eq!(config["icache"]["access"], "ReadOnly");
    assert_eq!(
        config["icache"].get("writePolicy"),
        Some(&serde_json::Value::Null)
    );
    assert_eq!(config["dcache"]["access"], "ReadWrite");
    assert_eq!(config["dcache"]["writePolicy"], "WriteThrough");

    let trace = nzea_trace::Trace::read(&tmp.path().join("rtl/trace.json")).unwrap();
    let ic = trace.module_for("TOP.NzeaTile.icache", None).unwrap();
    let dc = trace.module_for("TOP.NzeaTile.dcache", None).unwrap();
    assert_eq!(Some(dc), trace.module_for("tb.dut", Some("DCache")));
    assert!(trace.module_for("TOP.NzeaTile.unknown", None).is_none());
    let xbar = trace.module_for("TOP.NzeaTile.xbar", None).unwrap();
    assert_eq!(
        xbar.signals["ins.0.req.bits.addr"].rtl,
        "ins_0_req_bits_addr"
    );
    assert!(!ic.signals.contains_key("top.req.bits.wen"));
    assert_eq!(dc.signals["top.req.bits.wen"].rtl, "top_req_bits_wen");
    assert_eq!(dc.signals["queueStageReq.wen"].rtl, "queueStageReq_wen");
    assert_eq!(dc.signals["loadValid"].width, 1);
    for cache in [ic, dc] {
        assert_eq!(cache.channels["top.req"], nzea_trace::Protocol::Decoupled);
        assert_eq!(
            cache.signals["top.req.ready"].direction,
            nzea_trace::Direction::Output
        );
        assert_eq!(
            cache.signals["top.resp.ready"].direction,
            nzea_trace::Direction::Input
        );
        assert_eq!(cache.signals["top.req.bits.addr"].width, 32);
        assert_eq!(
            cache.signals["refillState"].enum_name.as_deref(),
            Some("RefillState")
        );
        assert_eq!(cache.enums["RefillState"].variants["Run"], 1);
    }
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
    assert_eq!(config["icache"]["access"], "ReadOnly");
    assert_eq!(
        config["icache"].get("writePolicy"),
        Some(&serde_json::Value::Null)
    );
    assert_eq!(config["dcache"]["sets"], 4);
    assert_eq!(config["dcache"]["ways"], 2);
    assert_eq!(config["dcache"]["lineBytes"], 16);
    assert_eq!(config["dcache"]["replacement"], "Nmru");
    assert_eq!(config["dcache"]["access"], "ReadWrite");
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
        "--icache: sets must be a power of two",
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
        &["--target", "tile", "--icache", "2x2x8:plru:registers:wb"],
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
