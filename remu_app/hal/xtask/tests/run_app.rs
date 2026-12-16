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
    assert!(script.contains("remu_app_microbench.node0,isa=riscv32imf,platform=remu"));
}
