use std::process::Command;

#[test]
fn rv32imf_run_app_enables_f_for_both_cargo_and_the_node() {
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args([
            "print",
            "run-app",
            "microbench",
            "target=riscv32imf",
            "backend=remu",
        ])
        .env_remove("REMU_BUILD_INPUTS")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let script = String::from_utf8(output.stdout).unwrap();
    assert!(script.contains(r#"--target "riscv32im-unknown-none-elf""#));
    assert!(script.lines().any(|line| {
        line.contains("CARGO_TARGET_RISCV32IM_UNKNOWN_NONE_ELF_RUSTFLAGS")
            && line.contains("link-arg=-Tmemory.x")
            && line.contains("-C target-feature=+f")
    }));
    assert!(script.contains(r#"/crates/app/hal""#));
    assert!(script.contains(r#"-p "app_microbench""#));
    assert!(script.contains("/app_microbench.node0,isa=riscv32imf,platform=remu"));
}

#[test]
fn host_uses_the_full_nested_package_name() {
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["print", "run-app", "mnist_generator", "--platform", "host"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    let script = String::from_utf8(output.stdout).unwrap();
    assert!(script.contains(r#"-p "app_mnist_generator""#), "{script}");
}

#[test]
fn rcore_uses_platform_images_and_the_user_elf_from_the_cargo_target_dir() {
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args([
            "print",
            "run-app",
            "hello_world",
            "target=riscv64im",
            "--platform",
            "rcore",
        ])
        .env("CARGO_TARGET_DIR", "custom-target")
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    let script = String::from_utf8(output.stdout).unwrap();
    for expected in [
        r#"-p "rcore_firmware""#,
        r#"-p "rcore_kernel""#,
        r#"-p "app_hello_world""#,
        "/crates/app/rcore/rcore64.json",
        "elf=custom-target/riscv64im-unknown-none-elf/release/rcore_kernel",
        "firmware=custom-target/riscv64im-unknown-none-elf/release/rcore_firmware",
        "app=custom-target/rcore64/release/app_hello_world",
    ] {
        assert!(script.contains(expected), "{script}");
    }
}

#[test]
fn cosim_lists_remain_single_values_after_nushell_expands_the_command() {
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args([
            "print",
            "run-app",
            "microbench",
            "target=riscv32im",
            "backend=cosim",
            "sim-opt=bpu=tage:64:8:3:2:8/4/5,8/8/6",
            "sim-opt=watchdog=3x5",
            "difftest=remu",
        ])
        .env_remove("REMU_BUILD_INPUTS")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let script = String::from_utf8(output.stdout).unwrap();
    let (_, node) = script
        .lines()
        .last()
        .unwrap()
        .split_once("--node ")
        .unwrap();
    let result = Command::new("nu")
        .args([
            "--no-config-file",
            "--commands",
            &format!("print -n {node}"),
        ])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let value = String::from_utf8(result.stdout).unwrap();
    let expected = concat!(
        ",isa=riscv32im,platform=cosim,",
        r#"sim-opt="bpu=tage:64:8:3:2:8/4/5,8/8/6","#,
        "sim-opt=watchdog=3x5,difftest=remu",
    );
    assert!(value.ends_with(expected), "{value}");
}
