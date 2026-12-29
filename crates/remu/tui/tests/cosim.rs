use std::process::Command;

#[test]
fn missing_generator_is_reported_once_without_aborting() {
    let result = Command::new(env!("CARGO_BIN_EXE_remu_tui"))
        .env("PATH", "")
        .args([
            "--node",
            "isa=riscv32im,platform=cosim",
            "--batch",
            "--startup",
            "continue",
        ])
        .output()
        .unwrap();
    let message = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(1), "{message}");
    assert_eq!(message.matches("firtool").count(), 1, "{message}");
    assert!(!message.contains("panicked"), "{message}");
}
