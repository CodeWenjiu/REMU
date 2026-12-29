use nzea_test::{TempDir, run};
use std::{collections::HashSet, fs, path::Path};

const CLI: &str = env!("CARGO_BIN_EXE_rtl_cli");

fn files(dir: &Path) -> HashSet<String> {
    let mut names = HashSet::new();
    for file in fs::read_to_string(dir.join("filelist.f")).unwrap().lines() {
        assert!(dir.join(file).is_file(), "missing {file}");
        assert!(names.insert(file.to_owned()), "duplicate {file}");
    }
    names
}

#[test]
fn design_and_module_names_share_the_target_option() {
    let tmp = TempDir::new("cli_targets");
    let help = run(CLI, &["--help"], tmp.path());
    assert!(help.contains("alu, bru, sysu, int-path, core, tile, subject, fpga"));
}

#[test]
fn module_targets_print_standalone_rtl_by_default() {
    let tmp = TempDir::new("cli_modules");
    for (target, top) in [
        ("alu", "Alu"),
        ("bru", "Bru"),
        ("sysu", "Sysu"),
        ("int-path", "IntPath"),
    ] {
        let rtl = run(CLI, &["--target", target, "--isa", "riscv64i"], tmp.path());
        assert!(rtl.contains(&format!("module {top}(")));
        assert!(rtl.contains("[63:0]"));
        assert!(!rtl.contains("Dpi"));
    }
    assert!(!tmp.path().join("build").exists());
}

#[test]
fn integer_path_split_output_includes_the_selected_extensions_without_design_metadata() {
    let tmp = TempDir::new("cli_int_path");
    run(
        CLI,
        &[
            "--target",
            "int-path",
            "--isa",
            "riscv64imc",
            "--flow",
            "yosys",
            "--alu",
            "fast",
            "--mul",
            "iterative",
            "--div",
            "radix4",
            "--outDir",
            "rtl",
        ],
        tmp.path(),
    );
    let dir = tmp.path().join("rtl");
    let list = files(&dir);
    for name in [
        "IntPath.sv",
        "Alu.sv",
        "Bru.sv",
        "Sysu.sv",
        "Mul.sv",
        "Div.sv",
    ] {
        assert!(list.contains(name), "missing {name}");
    }
    assert!(
        fs::read_to_string(dir.join("IntPath.sv"))
            .unwrap()
            .contains("is_rvc")
    );
    assert!(!dir.join("resolved-config.json").exists());
    assert!(!dir.join("IntPath.stats.toml").exists());
    let trace = nzea_trace::Trace::read(&dir.join("trace.json")).unwrap();
    assert_eq!(trace.modules["Bru"].enums["BruOp"].variants["Bgeu"], 128);
}

#[test]
fn alu_bytecode_defaults_to_carry_and_accepts_style_overrides() {
    let tmp = TempDir::new("cli_alu_bytecode");
    let bytecode = |args: &[&str]| {
        let output = std::process::Command::new(CLI)
            .args(["--target", "alu", "--bytecode"])
            .args(args)
            .current_dir(tmp.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(output.stdout.starts_with(b"ML\xefR"));
        output.stdout
    };
    let default = bytecode(&[]);
    assert_eq!(default, bytecode(&["--alu", "carry"]));
    assert_ne!(default, bytecode(&["--alu", "fast"]));
}

#[test]
fn explicit_synthesis_output_preserves_default_simulation_dump() {
    let tmp = TempDir::new("cli_core");
    run(CLI, &[], tmp.path());
    let sim = tmp.path().join("build/core/yosys/riscv32i");
    let list = files(&sim);
    assert!(list.contains("NzeaDpiCommitTrace.sv"));
    assert!(list.contains("stat_core_middle_inst_commit.sv"));
    assert!(!list.contains("stat_core_middle_fp_wait.sv"));
    for event in [
        "ibus_req",
        "ibus_stall",
        "ibus_req_idle",
        "ibus_resp",
        "ibus_resp_stall",
        "ibus_resp_idle",
        "fetch_fire",
    ] {
        assert!(list.contains(&format!("stat_core_{event}.sv")), "{event}");
    }
    assert!(!list.contains("stat_core_ibus_req_stall.sv"));
    assert!(list.contains("stat_bench_timer_bucket_31.sv"));
    let schema = fs::read_to_string(sim.join("NzeaCore.stats.toml")).unwrap();
    assert!(schema.contains("stat_core_middle_inst_commit / stat_core_middle_cycle"));
    run(
        CLI,
        &[
            "--flow",
            "yosys",
            "--defaultPc",
            "0x20000000",
            "--out-dir",
            "hardware",
        ],
        tmp.path(),
    );
    assert!(sim.join("NzeaCore.stats.toml").is_file());
    let hw = tmp.path().join("hardware");
    let list = files(&hw);
    assert!(list.contains("NzeaCore.sv"));
    let trace = nzea_trace::Trace::read(&hw.join("trace.json")).unwrap();
    for (path, module) in [
        ("NzeaCore.core.front.ifu", "Ifu"),
        ("NzeaCore.core.middle", "Middle"),
        ("NzeaCore.core.back.int_0", "IntPath"),
        ("NzeaCore.core.back.mem", "MemPath"),
    ] {
        assert_eq!(trace.module_for(path, None), Some(&trace.modules[module]));
    }
    assert!(
        fs::read_to_string(hw.join("Back.sv"))
            .unwrap()
            .contains("IntPath int_0 (")
    );
    assert!(
        !list
            .iter()
            .any(|n| n.starts_with("stat_") || n.contains("Dpi"))
    );
    let config: serde_json::Value =
        serde_json::from_slice(&fs::read(hw.join("resolved-config.json")).unwrap()).unwrap();
    assert_eq!(config["defaultPc"], 0x2000_0000);
    assert_eq!(config["flow"], "yosys");
}

#[test]
fn switching_flows_removes_simulation_metadata_from_the_default_directory() {
    let tmp = TempDir::new("cli_workspace");
    let dir = tmp.path().join("build/core/yosys/riscv32i");
    run(CLI, &[], tmp.path());
    assert!(dir.join("NzeaCore.stats.toml").is_file());
    run(CLI, &["--flow", "yosys"], tmp.path());
    let list = files(&dir);
    assert!(list.contains("NzeaCore.sv"));
    assert!(
        !list
            .iter()
            .any(|name| name.starts_with("stat_") || name.contains("Dpi"))
    );
    assert!(!dir.join("NzeaCore.stats.toml").exists());
}

#[test]
fn fpga_dumps_isolate_fast_boot_by_default() {
    let tmp = TempDir::new("cli_fpga");
    run(CLI, &["--target", "fpga"], tmp.path());
    let board = tmp.path().join("build/fpga/lxb_artix7/riscv32i");
    run(CLI, &["--target", "fpga", "--fast-boot"], tmp.path());
    let fast = tmp.path().join("build/fpga/lxb_artix7/riscv32i-fast-boot");
    assert!(files(&fast).contains("Top.sv"));
    assert!(files(&board).contains("Top.sv"));
    run(
        "iverilog",
        &[
            "-g2012",
            "-i",
            "-t",
            "null",
            "-s",
            "Top",
            "Top.sv",
            "BoardLogic.sv",
        ],
        &board,
    );
    for file in [
        "ipfiles.f",
        "xcdfiles.f",
        "simfiles.f",
        "resolved-config.json",
    ] {
        assert!(board.join(file).is_file(), "missing {file}");
    }
}

#[test]
fn reset_alignment_depends_on_compressed_instructions() {
    let tmp = TempDir::new("cli_compressed");
    for isa in ["riscv32ic", "riscv64imc", "riscv32i", "riscv64im"] {
        let output = std::process::Command::new(CLI)
            .args([
                "--isa",
                isa,
                "--flow",
                "yosys",
                "--default-pc",
                "0x80000002",
            ])
            .current_dir(tmp.path())
            .output()
            .unwrap();
        if isa.ends_with('c') {
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let dir = tmp.path().join("build/core/yosys").join(isa);
            assert!(files(&dir).contains("Ifu.sv"));
        } else {
            assert!(!output.status.success());
            assert!(String::from_utf8_lossy(&output.stderr).contains("instruction alignment"));
        }
    }
}

#[test]
fn robot_tile_has_clocked_reads_and_counters() {
    let tmp = TempDir::new("cli_tile");
    run(
        CLI,
        &[
            "--target", "tile", "--tcm", "true", "--icache", "none", "--dcache", "none",
            "--outDir", "tile rtl",
        ],
        tmp.path(),
    );
    let dir = tmp.path().join("tile rtl");
    let list = files(&dir);
    assert!(list.contains("NzeaDpiI2cRead.sv"));
    assert!(list.contains("stat_motion_frames.sv"));
    assert!(list.contains("stat_core_back_int_bp_branch.sv"));
    let schema = fs::read_to_string(dir.join("NzeaTile.stats.toml")).unwrap();
    assert_eq!(schema.matches("[[counter]]").count(), 73);
    assert_eq!(schema.matches("[[derived]]").count(), 3);
    run(
        "verilator",
        &[
            "--lint-only",
            "--top-module",
            "NzeaTile",
            "-f",
            "filelist.f",
        ],
        &dir,
    );
}

#[test]
fn execution_settings_drive_hardware_and_metadata() {
    let tmp = TempDir::new("cli_policy");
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
            "off",
        ],
        tmp.path(),
    );
    let dir = tmp.path().join("build/core/yosys/riscv32im");
    let list = files(&dir);
    assert!(!list.contains("Bpu.sv"));
    assert!(list.contains("Mul.sv") && list.contains("Div.sv"));
    let config: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.join("resolved-config.json")).unwrap()).unwrap();
    assert_eq!(config["alu"], "Fast");
    assert_eq!(config["mul"], "Iterative");
    assert_eq!(config["div"], "Radix4");
    assert_eq!(config["bypass"], "Commit");
    assert_eq!(config["lsqDepth"], 8);
    assert_eq!(config["front"], "ibuf4");
    assert!(config["bpu"].is_null());
    run(
        CLI,
        &[
            "--isa",
            "riscv32im",
            "--flow",
            "yosys",
            "--bpu",
            "bimodal:32:8",
        ],
        tmp.path(),
    );
    assert!(files(&dir).contains("Bpu.sv"));
}

#[test]
fn bpu_modifiers_round_trip_into_resolved_configuration() {
    let tmp = TempDir::new("cli_bpu_modifiers");
    let dir = tmp.path().join("build/core/yosys/riscv32im");
    for token in [
        "bimodal:32:8+ras:4+returns:btb+predecode:both+btb:regs",
        "bimodal:64:4+pht:regs+btb:ram+protect:3+read:ahead",
        "bimodal:64:8+targets:conditional+target:page+pht:ram+btb:regs+protect:0+read:ahead",
        "gshare:64:32:6+ras:2+returns:4+predecode:both+index:xor+targets:conditional+history:spec",
        "gshare:128:32:6+pht:ram+btb:ram+protect:0+targets:split+index:xor+history:spec+read:ahead",
        "tage:64:32:3:2:16/4/6,16/8/7,16/16/8,16/32/9+pht:regs+ras:2+returns:4+predecode:both+btb:regs+index:xor+targets:conditional+history:spec+train:pipe+ways:4+fill:pipe+lookup:staged+snapshots:4+restart:early+read:ahead+target:page",
    ] {
        run(
            CLI,
            &["--isa", "riscv32im", "--flow", "yosys", "--bpu", token],
            tmp.path(),
        );
        let config: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.join("resolved-config.json")).unwrap()).unwrap();
        assert_eq!(config["bpu"], token);
    }
}

#[test]
fn bpu_rejects_invalid_modifiers() {
    let tmp = TempDir::new("cli_bpu_reject");
    for (token, expected) in [
        ("bimodal:32:8+returns:8", "returns requires ras"),
        ("bimodal:32:8+returns:btb", "returns requires ras"),
        ("bimodal:32:8+ras:0", "ras depth"),
        ("bimodal:32:8+ras:4097", "ras depth"),
        ("bimodal:32:8+ras:4+ras:8", "duplicate bpu option"),
        (
            "bimodal:32:8+predecode:both+predecode:off",
            "duplicate bpu option",
        ),
        ("bimodal:32:8+btb:regs+btb:regs", "duplicate bpu option"),
        (
            "bimodal:32:8+ras:4+returns:btb+returns:8",
            "duplicate bpu option",
        ),
        ("bimodal:32:8+btb:other", "regs or ram"),
        ("bimodal:32:8+pht:other", "regs or ram"),
        ("bimodal:32:8+pht:regs+pht:regs", "duplicate bpu option"),
        ("bimodal:32:8+read:later", "read must be next or ahead"),
        ("bimodal:32:8+target:page", "conditional branches"),
        ("bimodal:32:8+target:partial", "target must be full or page"),
        ("bimodal:32:8+protect:-1", "non-negative"),
        ("bimodal:32:8+protect:abc", "non-negative"),
        ("bimodal:32:8+ways:2+protect:1", "zero protection"),
        ("bimodal:32:8+protect:1+protect:2", "duplicate bpu option"),
        ("bimodal:32:8+snapshots:4", "snapshots require history"),
        ("bimodal:32:8+history:spec", "speculation requires history"),
        ("bimodal:32:8+lookup:staged", "require TAGE"),
        ("bimodal:32:8+train:pipe", "require TAGE"),
        ("bimodal:32:8+fill:pipe", "multiway BTB"),
        ("bimodal:32:8+restart:early", "correction source"),
        ("bimodal:32:8+ways:3", "power of two"),
        ("bimodal:32:8+ways:16", "at least two sets"),
        ("gshare:64:32:6+targets:shared", "history requires"),
        (
            "bimodal:64:8+ras:2+returns:btb+targets:conditional",
            "conditional targets require",
        ),
        ("bimodal:32:8+index:xor+index:low", "duplicate bpu option"),
        ("tage:64:32:3:2:16/8/7,16/4/6", "strictly increase"),
        ("gshare:64:32:0", "gshare history"),
        ("tage:64:32:3:2:16/4/6+snapshots:3", "power of two"),
        ("bimodal:32:8+predecode:none", "predecode must be"),
        ("bimodal:32:8+", "malformed bpu modifier"),
        ("bimodal:32", "expected off or bimodal:entries:targets"),
        (
            "bimodal:64:3",
            "BPU sizes must be powers of two from 2 to 4096",
        ),
    ] {
        let output = std::process::Command::new(CLI)
            .args(["--bpu", token])
            .current_dir(tmp.path())
            .output()
            .unwrap();
        assert!(!output.status.success(), "accepted {token}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(expected),
            "missing {expected:?} for {token}:\n{stderr}"
        );
    }
}

#[test]
fn subject_filelist_includes_every_boundary() {
    let tmp = TempDir::new("cli_subject");
    run(CLI, &["--target", "subject"], tmp.path());
    let list = files(&tmp.path().join("build/subject-rtl"));
    let trace = nzea_trace::Trace::read(&tmp.path().join("build/subject-rtl/trace.json")).unwrap();
    assert_eq!(trace.roots.len(), 4);
    for name in ["IbusDpiDevice", "BusDpiDevice", "Clint", "BenchTimer"] {
        assert!(trace.roots.contains(name));
        assert!(trace.modules.contains_key(name));
    }
    for name in [
        "IbusDpiDevice.sv",
        "BusDpiDevice.sv",
        "Clint.sv",
        "BenchTimer.sv",
        "NzeaDpiBusWrite.sv",
    ] {
        assert!(list.contains(name), "missing {name}");
    }
    assert_eq!(
        list.iter()
            .filter(|n| n.starts_with("stat_bench_timer_"))
            .count(),
        37
    );
}
