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
    let dir = tmp.path().join("build/rust/riscv32im/core");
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
    let dir = tmp.path().join("build/rust/riscv32im/core");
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
    let dir = tmp.path().join("build/rust/riscv32im/core");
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
        "LSQ depth must be 0 or a power of two",
    );
    reject(
        &tmp,
        &["--profile", "ppa", "--lsqDepth", "0"],
        "store buffer requires a completion queue",
    );
    reject(
        &tmp,
        &["--front", "ibuf3"],
        "ibufDepth must be 0 or a power of two",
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
