use serde_json::Value;
use std::process::{Command, Output};

pub(crate) fn pulse(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pulse_cli"))
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests"))
        .arg("--json")
        .args(args)
        .output()
        .unwrap()
}

pub(crate) fn query(args: &[&str]) -> Value {
    let output = pulse(args);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}
