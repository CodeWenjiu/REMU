use nzea::Circuit;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(clap::Args)]
pub(super) struct OutputArgs {
    #[arg(
        long,
        conflicts_with = "bytecode",
        help = "Retain internal ports for hierarchical RTL testbenches"
    )]
    pub(super) keep_ports: bool,
    #[arg(long, conflicts_with_all = ["out_dir", "bytecode"], help = "Print one SystemVerilog file without sidecar artifacts")]
    pub(super) stdout: bool,
    #[arg(
        long,
        alias = "outDir",
        help = "Split RTL directory (default: build/<target>/<platform>/<isa>, build/subject-rtl for subject)"
    )]
    pub(super) out_dir: Option<PathBuf>,
    #[arg(
        long,
        conflicts_with = "out_dir",
        help = "Write binary MLIR to stdout instead of running firtool"
    )]
    pub(super) bytecode: bool,
}

impl OutputArgs {
    pub(super) fn emit(&self, name: &str, design: &Circuit) -> io::Result<()> {
        self.emit_rtl(name, design)?;
        if let Some(dir) = &self.out_dir {
            design.trace().write(dir)?;
        }
        Ok(())
    }

    pub(super) fn emit_rtl(&self, name: &str, design: &Circuit) -> io::Result<()> {
        if !design.verify() {
            return Err(io::Error::other(format!(
                "CIRCT verification failed for {name}"
            )));
        }
        let bytes = design.bytecode();
        if self.bytecode {
            return io::stdout().lock().write_all(&bytes);
        }
        lower(&bytes, self.out_dir.as_deref(), self.keep_ports)
    }
}

fn lower(bytes: &[u8], dir: Option<&Path>, keep_ports: bool) -> io::Result<()> {
    let mut firtool = Command::new("firtool");
    firtool.args([
        "--format=mlir",
        "--disable-all-randomization",
        "--strip-debug-info",
        "--lowering-options=disallowLocalVariables,disallowPackedArrays,noAlwaysComb",
    ]);
    if keep_ports {
        firtool.arg("--disable-opt");
    }
    if let Some(dir) = dir {
        std::fs::create_dir_all(dir)?;
        firtool.args(["--split-verilog", "-o"]).arg(dir);
    }
    let mut child = firtool.stdin(Stdio::piped()).spawn()?;
    let write = child.stdin.take().unwrap().write_all(bytes);
    let status = child.wait()?;
    if !status.success() {
        return Err(io::Error::other(format!("firtool failed: {status}")));
    }
    write
}

pub(super) fn write_sources(dir: &Path, sources: Vec<(&str, String)>) -> io::Result<()> {
    let mut list = std::fs::OpenOptions::new()
        .append(true)
        .open(dir.join("filelist.f"))?;
    for (name, source) in sources {
        std::fs::write(dir.join(name), source)?;
        writeln!(list, "{name}")?;
    }
    Ok(())
}
