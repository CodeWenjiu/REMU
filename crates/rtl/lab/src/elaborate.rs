use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use nzea::Circuit;

pub(crate) fn dump(
    design: &Circuit,
    module: &str,
    out: &Path,
    preserve_names: bool,
) -> Result<(), String> {
    if !design.verify() {
        return Err("CIRCT verification failed".to_owned());
    }
    fs::create_dir_all(out).map_err(|error| format!("cannot create {}: {error}", out.display()))?;
    let bytes = design.bytecode();
    let mut command = Command::new("firtool");
    command.args([
        "--format=mlir",
        "--split-verilog",
        "--disable-all-randomization",
        "--strip-debug-info",
        "--lowering-options=locationInfoStyle=wrapInAtSquareBracket,disallowLocalVariables,disallowPackedArrays,noAlwaysComb",
        "-o",
    ]);
    command.arg(out);
    if preserve_names {
        command.arg("--preserve-values=named");
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|error| format!("firtool is required in PATH: {error}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(&bytes)
            .map_err(|error| format!("firtool input for {module}: {error}"))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|error| format!("firtool for {module}: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "firtool failed for {module}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(())
}
