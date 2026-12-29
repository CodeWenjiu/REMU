use nzea_test::{TempDir, run};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

const CLI: &str = env!("CARGO_BIN_EXE_rtl_cli");

fn read_config(dir: &Path) -> Value {
    serde_json::from_slice(&fs::read(dir.join("resolved-config.json")).unwrap()).unwrap()
}

fn reject(tmp: &TempDir, args: &[&str], expected: &str) {
    let output = Command::new(CLI)
        .args(args)
        .current_dir(tmp.path())
        .output()
        .unwrap();
    assert!(!output.status.success(), "accepted {args:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(expected),
        "missing {expected:?} for {args:?}:\n{stderr}"
    );
}

#[test]
fn profiles_resolve_scala_presets() {
    let tmp = TempDir::new("cli_profiles");
    let dir = tmp.path().join("build/core/yosys/riscv32im");
    let ppa_bpu = "bimodal:64:8+ras:2+btb:regs+returns:4+targets:conditional+predecode:pair";
    let ipc_bpu = "tage:64:32:3:2:16/4/6,16/8/7,16/16/8,16/32/9+ras:2+returns:4+targets:conditional+ways:4+fill:pipe+restart:early+read:ahead+lookup:staged+train:pipe+history:spec+index:xor+predecode:both";
    for (profile, alu, mul, div, bypass, lsq, front, bpu, power, mem, csr, fpu) in [
        (
            "baseline",
            "Compact",
            "Balanced",
            "Restoring1b",
            "Execute",
            4,
            "coupled",
            Some("bimodal:64:4"),
            "isolate",
            "sb0:lsu",
            "sideband",
            "serial",
        ),
        (
            "area",
            "Compact",
            "Iterative",
            "Restoring1b",
            "Commit",
            0,
            "coupled",
            None,
            "isolate",
            "sb0:lsu",
            "sideband",
            "serial",
        ),
        (
            "ppa",
            "Compact",
            "Balanced",
            "EarlyOut",
            "Execute",
            4,
            "coupled",
            Some(ppa_bpu),
            "isolate",
            "sb2:lsu",
            "sideband",
            "pipelined",
        ),
        (
            "freq",
            "Fast",
            "DeepPipe",
            "EarlyOut",
            "Execute",
            4,
            "coupled",
            Some("bimodal:64:4"),
            "none",
            "sb2:lsu",
            "sideband",
            "pipelined",
        ),
        (
            "ipc",
            "Fast",
            "Balanced",
            "Radix4",
            "Execute",
            8,
            "ibuf8",
            Some(ipc_bpu),
            "isolate",
            "sb4:lsu",
            "sideband",
            "pipelined",
        ),
    ] {
        run(
            CLI,
            &[
                "--isa",
                "riscv32im",
                "--flow",
                "yosys",
                "--profile",
                profile,
            ],
            tmp.path(),
        );
        let config = read_config(&dir);
        assert_eq!(config["profile"], profile);
        assert_eq!(config["alu"], alu);
        assert_eq!(config["mul"], mul);
        assert_eq!(config["div"], div);
        assert_eq!(config["bypass"], bypass);
        assert_eq!(config["lsqDepth"].as_u64(), Some(lsq));
        assert_eq!(config["front"], front);
        assert_eq!(config["bpu"], json!(bpu));
        assert_eq!(config["power"], power);
        assert_eq!(config["mem"], mem);
        assert_eq!(config["csrPath"], csr);
        assert_eq!(config["fpu"], fpu);
        assert_eq!(config["issue"], "single");
    }
}

#[test]
fn policy_overrides_override_profiles_and_accept_explicit_defaults() {
    let tmp = TempDir::new("cli_profile_overrides");
    let dir = tmp.path().join("build/core/yosys/riscv32im");
    run(
        CLI,
        &[
            "--isa",
            "riscv32im",
            "--flow",
            "yosys",
            "--profile",
            "ipc",
            "--alu",
            "compact",
            "--mul",
            "balanced",
            "--div",
            "restoring1b",
            "--bypass",
            "execute",
            "--lsqDepth",
            "4",
            "--front",
            "coupled",
            "--bpu",
            "off",
            "--power",
            "isolate",
            "--mem",
            "sb0:lsu",
            "--csrPath",
            "sideband",
            "--fpu",
            "serial",
            "--issue",
            "single",
        ],
        tmp.path(),
    );
    let config = read_config(&dir);
    assert_eq!(config["profile"], "ipc");
    assert_eq!(config["alu"], "Compact");
    assert_eq!(config["mul"], "Balanced");
    assert_eq!(config["div"], "Restoring1b");
    assert_eq!(config["bypass"], "Execute");
    assert_eq!(config["lsqDepth"].as_u64(), Some(4));
    assert_eq!(config["front"], "coupled");
    assert_eq!(config["bpu"], Value::Null);
    assert_eq!(config["power"], "isolate");
    assert_eq!(config["mem"], "sb0:lsu");
    assert_eq!(config["csrPath"], "sideband");
    assert_eq!(config["fpu"], "serial");
    assert_eq!(config["issue"], "single");

    run(
        CLI,
        &[
            "--isa",
            "riscv32im",
            "--flow",
            "yosys",
            "--alu",
            "fast",
            "--mul",
            "iterative",
            "--div",
            "radix4",
            "--bypass",
            "commit",
            "--lsqDepth",
            "8",
            "--front",
            "ibuf4",
            "--bpu",
            "gshare:64:32:6",
            "--power",
            "none",
            "--mem",
            "sb2:cq",
            "--csrPath",
            "per-entry",
            "--fpu",
            "pipelined",
            "--issue",
            "single",
        ],
        tmp.path(),
    );
    let config = read_config(&dir);
    assert_eq!(config["profile"], "baseline");
    assert_eq!(config["alu"], "Fast");
    assert_eq!(config["mul"], "Iterative");
    assert_eq!(config["div"], "Radix4");
    assert_eq!(config["bypass"], "Commit");
    assert_eq!(config["lsqDepth"].as_u64(), Some(8));
    assert_eq!(config["front"], "ibuf4");
    assert_eq!(config["bpu"], "gshare:64:32:6");
    assert_eq!(config["power"], "none");
    assert_eq!(config["mem"], "sb2:cq");
    assert_eq!(config["csrPath"], "per-entry");
    assert_eq!(config["fpu"], "pipelined");
    assert_eq!(config["issue"], "single");
}

#[test]
fn accepts_zero_lsq_csr_path_alias_and_case_insensitive_policy_tokens() {
    let tmp = TempDir::new("cli_profile_aliases");
    let dir = tmp.path().join("build/core/yosys/riscv32im");
    run(
        CLI,
        &[
            "--isa",
            "riscv32im",
            "--flow",
            "yosys",
            "--profile",
            "PPA",
            "--lsqDepth",
            "0",
            "--mem",
            "sb0:CQ",
            "--csr-path",
            "PER-ENTRY",
            "--power",
            "off",
            "--fpu",
            "PIPELINED",
            "--issue",
            "SINGLE",
            "--front",
            "IBUF0",
        ],
        tmp.path(),
    );
    let config = read_config(&dir);
    assert_eq!(config["profile"], "ppa");
    assert_eq!(config["lsqDepth"].as_u64(), Some(0));
    assert_eq!(config["mem"], "sb0:cq");
    assert_eq!(config["csrPath"], "per-entry");
    assert_eq!(config["power"], "none");
    assert_eq!(config["fpu"], "pipelined");
    assert_eq!(config["issue"], "single");
    assert_eq!(config["front"], "coupled");
    assert_eq!(
        config["bpu"],
        "bimodal:64:8+ras:2+btb:regs+returns:4+targets:conditional+predecode:pair"
    );
}

#[test]
fn module_targets_reject_unrelated_design_and_execution_options() {
    let tmp = TempDir::new("cli_module_reject");
    for (target, option, value, message) in [
        ("alu", "--defaultPc", "0x80000000", "--default-pc"),
        ("bru", "--clockHz", "50000000", "--clock-hz"),
        ("sysu", "--platform", "yosys", "--platform"),
        ("int-path", "--flow", "verilator", "--flow"),
        ("alu", "--board", "lxb_artix7", "--target fpga"),
        ("bru", "--icache", "none", "--target tile"),
        ("int-path", "--front", "coupled", "--front"),
        ("int-path", "--bpu", "off", "processor target"),
        ("bru", "--alu", "carry", "--alu"),
        ("alu", "--pc-step", "prefix", "--pc-step"),
        ("int-path", "--div", "radix4", "M-enabled"),
    ] {
        reject(&tmp, &["--target", target, option, value], message);
    }
    reject(
        &tmp,
        &["--target", "alu", "--isa", "riscv32im", "--mul", "dsp"],
        "M-enabled",
    );
}

#[test]
fn rejects_invalid_profile_policy_and_queue_combinations() {
    let tmp = TempDir::new("cli_profile_reject");
    reject(&tmp, &["--profile", "turbo"], "unknown profile");
    reject(
        &tmp,
        &["--target", "alu", "--profile", "area"],
        "--profile requires a processor target",
    );
    reject(&tmp, &["--power", "wattage"], "unknown power policy");
    reject(&tmp, &["--mem", "sb3:lsu"], "power of two");
    reject(&tmp, &["--mem", "sb1:lsu"], "power of two");
    reject(&tmp, &["--mem", "sb2:cache"], "unknown lsu format location");
    reject(&tmp, &["--mem", "bogus"], "invalid mem policy");
    reject(&tmp, &["--csrPath", "both"], "unknown csr path");
    reject(&tmp, &["--fpu", "double"], "unknown fpu style");
    reject(&tmp, &["--issue", "dual"], "unknown issue policy");
    reject(
        &tmp,
        &["--lsqDepth", "3"],
        "completion queue depth must be 0 or a power of two",
    );
    reject(
        &tmp,
        &["--profile", "ppa", "--lsqDepth", "0"],
        "store buffer requires a completion queue",
    );
    reject(
        &tmp,
        &["--front", "ibuf3"],
        "ibufDepth must be a power of two",
    );
}

#[test]
fn fpga_applies_top_parameter_overrides() {
    let tmp = TempDir::new("cli_profiles_fpga");
    let ipc_bpu = "tage:64:32:3:2:16/4/6,16/8/7,16/16/8,16/32/9+ras:2+returns:4+targets:conditional+ways:4+fill:pipe+restart:early+read:ahead+lookup:staged+train:pipe+history:spec+index:xor+predecode:both";
    for (profile, mul, div, lsq, front, bpu, mem) in [
        (
            "baseline",
            "Dsp",
            "Restoring1b",
            4,
            "coupled",
            Some("bimodal:64:4+btb:regs"),
            "sb0:cq",
        ),
        (
            "area",
            "Iterative",
            "Restoring1b",
            0,
            "coupled",
            None,
            "sb0:lsu",
        ),
        ("ipc", "Dsp", "Radix4", 8, "ibuf8", Some(ipc_bpu), "sb4:lsu"),
    ] {
        let out = format!("fpga-{profile}");
        run(
            CLI,
            &[
                "--target",
                "fpga",
                "--isa",
                "riscv32im",
                "--flow",
                "yosys",
                "--profile",
                profile,
                "--outDir",
                out.as_str(),
            ],
            tmp.path(),
        );
        let config = read_config(&tmp.path().join(&out));
        assert_eq!(config["profile"], profile);
        assert_eq!(config["alu"], "Carry");
        assert_eq!(config["mul"], mul);
        assert_eq!(config["div"], div);
        assert_eq!(config["lsqDepth"].as_u64(), Some(lsq));
        assert_eq!(config["front"], front);
        assert_eq!(config["bpu"], json!(bpu));
        assert_eq!(config["mem"], mem);
    }
}

#[test]
fn effective_policy_explains_isa_and_target_changes() {
    let tmp = TempDir::new("cli_resolution");
    let dump = |args: &[&str]| {
        let mut argv = vec!["--flow", "yosys", "--out-dir", "rtl"];
        argv.extend_from_slice(args);
        run(CLI, &argv, tmp.path());
        read_config(&tmp.path().join("rtl"))
    };
    let cfg = dump(&[
        "--isa",
        "riscv32imc",
        "--bpu",
        "bimodal:64:4",
        "--front",
        "flow2",
    ]);
    assert_eq!(cfg["effective"]["bpu"], "bimodal:64:4");
    assert_eq!(cfg["effective"]["front"], "flow2");
    assert!(cfg["adjustments"]["bpu"].is_null());

    let cfg = dump(&["--isa", "riscv32imc", "--profile", "ipc", "--cq-depth", "2"]);
    assert_eq!(cfg["requested"]["profile"], "ipc");
    assert_eq!(cfg["requested"]["overrides"], json!({"cqDepth": 2}));
    assert_eq!(cfg["effective"]["cqDepth"], 2);
    assert_eq!(cfg["effective"]["front"], "ibuf8");
    assert_eq!(cfg["effective"]["pcStep"], "prefix");
    assert_eq!(cfg["effective"]["bpu"], Value::Null);
    assert_eq!(cfg["effective"]["fpu"], Value::Null);
    assert!(cfg["adjustments"]["bpu"].is_string());

    let cfg = dump(&[
        "--isa",
        "riscv32im",
        "--target",
        "fpga",
        "--alu",
        "fast",
        "--mul",
        "balanced",
        "--bpu",
        "bimodal:64:4+btb:ram",
        "--mem",
        "sb0:lsu",
    ]);
    let overrides = &cfg["requested"]["overrides"];
    assert_eq!(cfg["effective"]["pcStep"], "native");
    assert!(cfg["adjustments"]["pcStep"].is_string());
    assert_eq!(overrides["alu"], "fast");
    assert_eq!(overrides["mul"], "balanced");
    assert_eq!(overrides["bpu"], "bimodal:64:4+btb:ram");
    for (field, effective) in [
        ("alu", "Carry"),
        ("mul", "Dsp"),
        ("bpu", "bimodal:64:4+btb:regs"),
        ("mem", "sb0:cq"),
    ] {
        assert_eq!(cfg["effective"][field], effective);
        assert_eq!(cfg[field], effective);
        assert!(cfg["adjustments"][field].is_string());
    }

    let cfg = dump(&[
        "--isa",
        "riscv32im",
        "--front",
        "flow2",
        "--lsq-depth",
        "0",
        "--div",
        "early-out",
        "--mul",
        "deep-pipe",
        "--mem",
        "sb0:cq",
        "--csr-path",
        "per-entry",
        "--fpu",
        "pipelined",
    ]);
    assert_eq!(cfg["requested"]["overrides"]["div"], "early-out");
    assert_eq!(cfg["requested"]["overrides"]["mul"], "deep-pipe");
    assert_eq!(cfg["effective"]["front"], "flow2");
    assert_eq!(cfg["effective"]["mem"], "sb0:lsu");
    for key in ["csrPath", "fpu"] {
        assert!(cfg["effective"][key].is_null());
        assert!(cfg["adjustments"][key].is_string());
    }
    for (target, step, alu) in [("core", "native", "fast"), ("fpga", "prefix", "carry")] {
        let cfg = dump(&["--target", target, "--pc-step", step, "--alu", alu]);
        assert_eq!(cfg["requested"]["overrides"]["pcStep"], step);
        assert_eq!(cfg["effective"]["pcStep"], step);
        assert!(cfg["adjustments"].get("pcStep").is_none());
    }
}

#[test]
fn independent_float_and_compressed_extensions_remove_unused_units() {
    let tmp = TempDir::new("cli_float_without_m");
    run(
        CLI,
        &[
            "--isa",
            "riscv32ifc",
            "--front",
            "flow2",
            "--flow",
            "yosys",
            "--out-dir",
            "rtl",
        ],
        tmp.path(),
    );
    let dir = tmp.path().join("rtl");
    let cfg = read_config(&dir);
    let files = fs::read_to_string(dir.join("filelist.f")).unwrap();
    assert!(files.contains("FpIssue.sv"));
    assert_eq!(cfg["effective"]["fpu"], "serial");
    for (field, module) in [("mul", "Mul.sv"), ("div", "Div.sv"), ("bpu", "Bpu.sv")] {
        assert!(cfg["effective"][field].is_null());
        assert!(!files.contains(module));
    }
    reject(
        &tmp,
        &["--isa", "riscv32if", "--cq-depth", "32"],
        "FPU outstanding counter",
    );
    reject(
        &tmp,
        &[
            "--isa",
            "riscv32ic",
            "--bpu",
            "tage:64:8:3:2:16/8/6+lookup:staged",
        ],
        "single-stage BPU lookup",
    );
    reject(
        &tmp,
        &["--isa", "riscv32ic", "--bpu", "gshare:64:8:6+snapshots:2"],
        "no per-request snapshot queue",
    );
    reject(&tmp, &["--front", "flow0"], "ibufDepth");
}
