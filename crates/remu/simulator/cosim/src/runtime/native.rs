use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use nanospinner::Spinner;
use sha2::{Digest, Sha256};

use super::{
    cache::{hex, toolchain},
    run_silent,
};
use crate::RtlTarget;

pub(super) const LIBRARY: &str = "libcosim.so";

pub(super) fn fingerprint(
    target: &RtlTarget,
    isa: &str,
    xlen: u32,
    rtl: &str,
) -> io::Result<String> {
    let mut hasher = toolchain(
        &["verilator", "g++", "make"],
        &["CC", "CXX", "CXXFLAGS", "LDFLAGS", "VERILATOR_ROOT"],
    )?;
    for part in [target.as_str(), target.top_module(), isa, rtl] {
        hasher.update(Sha256::digest(part.as_bytes()));
    }
    hasher.update(xlen.to_le_bytes());
    hasher.update(include_bytes!("native.rs"));
    hasher.update(include_bytes!("../dpi.rs"));
    if isa == "riscv32imf" {
        hasher.update(fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("c_src/fp_trace.sv"),
        )?);
    }
    hasher.update(include_bytes!("../ffi.rs"));
    hasher.update(fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("c_src/cosim_wrapper.cpp"),
    )?);
    Ok(hex(&hasher.finalize()))
}

pub(super) fn digest(dir: &Path) -> io::Result<String> {
    Ok(hex(&Sha256::digest(fs::read(dir.join(LIBRARY))?)))
}

pub(super) fn compile(
    target: &RtlTarget,
    isa_str: &str,
    xlen: u32,
    generated: &Path,
    dir: &Path,
    key: &str,
) -> Result<(), String> {
    let t = target.as_str();
    let top_module = target.top_module();
    let vlog = generated.join("verilog");
    let v_build = dir.join("verilator_build");
    let prefix = format!("VTop_{}", &hex(&Sha256::digest(key.as_bytes()))[..16]);
    let mut spinner = StepSpinner::new(3, format!("building model {t}:{isa_str}..."));
    if v_build.exists() {
        fs::remove_dir_all(&v_build).map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(&v_build).map_err(|e| format!("mkdir verilator_build: {e}"))?;

    let cc = env::var("CC").unwrap_or_else(|_| "gcc".to_string());
    let cxx = env::var("CXX").unwrap_or_else(|_| "g++".to_string());
    let ccache_cc = format!("ccache {cc}");
    let ccache_cxx = format!("ccache {cxx}");

    let verilog_rel = "verilog";
    let filelist = vlog.join("filelist.f");
    let sv_files: Vec<_> = fs::read_to_string(&filelist)
        .map_err(|e| format!("{}: {e}", filelist.display()))?
        .lines()
        .map(str::trim)
        .filter(|s| s.ends_with(".sv"))
        .map(|s| format!("{verilog_rel}/{s}"))
        .collect();
    if sv_files.is_empty() {
        return Err(format!(
            "no SystemVerilog sources in {}",
            filelist.display()
        ));
    }

    // Append firtool memory init files
    let files = append_memory_inits(&vlog, verilog_rel, sv_files);
    let makeflags = format!("CC=\"{ccache_cc}\" CXX=\"{ccache_cxx}\"");
    let mut include = std::ffi::OsString::from("-I");
    include.push(&vlog);

    let mut vcmd = Command::new("verilator");
    vcmd.current_dir(generated)
        .env("CC", &ccache_cc)
        .env("CXX", &ccache_cxx)
        .args(["--cc", "--build", "--vpi", "--trace-fst"])
        .arg("-MAKEFLAGS")
        .arg(makeflags)
        .args(["-CFLAGS", "-fPIC", "--Mdir"])
        .arg(&v_build)
        .arg(include)
        .args(["--top-module", top_module, "--prefix", &prefix]);
    // An external design keeps its own lint waivers (or none): its warnings are
    // the upstream's, so only errors stop this build. Its hand-written state is
    // also not all reset, and Verilator would otherwise give every uninitialised
    // variable a fresh random value per run — the same input would then produce
    // a different cycle count each time.
    if target.subject().is_some() {
        vcmd.args(["-Wno-fatal", "--x-initial", "0"]);
    }
    vcmd.args(files);
    if isa_str == "riscv32imf" {
        if !fs::read_to_string(vlog.join("Middle.sv")).is_ok_and(|s| s.contains("fp_trace_valid")) {
            return Err("RV32IMF requires cosim Middle.fp_trace".into());
        }
        vcmd.arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("c_src/fp_trace.sv"));
    }

    run_silent(&mut vcmd, &format!("verilator {t}:{isa_str}"))?;
    spinner.inc(format!("compiling wrapper {t}:{isa_str}..."));

    let wrapper_cc = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("c_src/cosim_wrapper.cpp");
    let wrapper_o = dir.join("cosim_wrapper.o");
    let v_include = find_verilator_include()?;

    let mut wcmd = Command::new("g++");
    wcmd.arg("-std=c++17")
        .arg("-O2")
        .arg("-fPIC")
        .arg("-c")
        .arg(&wrapper_cc)
        .arg("-o")
        .arg(&wrapper_o)
        .arg("-isystem")
        .arg(v_include.join("vltstd"))
        .arg("-isystem")
        .arg(&v_include)
        .arg("-I")
        .arg(&v_build)
        .arg("-Wno-unused-parameter")
        .arg("-Wno-sign-compare")
        .arg(format!("-DCOSIM_MODEL_H=\"{prefix}.h\""))
        .arg(format!("-DCOSIM_MODEL_TYPE={prefix}"))
        .arg(format!("-DCOSIM_MODEL_KEY=\"{}\"", key))
        .arg(format!("-DCOSIM_XLEN={xlen}"));

    run_silent(&mut wcmd, &format!("wrapper compile {t}:{isa_str}"))?;
    spinner.inc(format!("linking {t}:{isa_str}..."));

    let so = dir.join(LIBRARY);
    let so_tmp = so.with_extension("so.tmp");
    let mut cmd = Command::new("g++");
    cmd.arg("-shared").arg("-fPIC").arg("-o").arg(&so_tmp);
    cmd.arg(&wrapper_o);
    cmd.arg("-Wl,--whole-archive");
    cmd.arg(v_build.join(format!("lib{prefix}.a")));
    cmd.arg(v_build.join("libverilated.a"));
    cmd.arg("-Wl,--no-whole-archive");
    cmd.arg("-lz");
    // verilated_fst_c (FST writer) references LZ4_* symbols.
    cmd.arg("-llz4");

    run_silent(&mut cmd, &format!("link {t}:{isa_str}"))?;
    fs::rename(&so_tmp, &so).map_err(|e| format!("rename: {e}"))?;

    spinner.done();
    Ok(())
}

struct StepSpinner {
    handle: nanospinner::SpinnerHandle,
    step: u64,
    total: u64,
}

impl StepSpinner {
    fn new(total: u64, msg: impl Into<String>) -> Self {
        let s = Spinner::new(format!("[1/{total}] {}", msg.into()));
        Self {
            handle: s.start(),
            step: 1,
            total,
        }
    }
    fn inc(&mut self, msg: impl Into<String>) {
        self.step += 1;
        self.handle
            .update(format!("[{}/{}] {}", self.step, self.total, msg.into()));
    }
    fn done(self) {
        self.handle.stop();
    }
}

fn append_memory_inits(verilog_dir: &Path, prefix: &str, mut files: Vec<String>) -> Vec<String> {
    let Ok(rd) = fs::read_dir(verilog_dir) else {
        return files;
    };
    let mut extra: Vec<String> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name();
            let name = name.to_str()?;
            if !name.ends_with("_init.sv") {
                return None;
            }
            Some(format!("{prefix}/{name}"))
        })
        .collect();
    extra.sort();
    files.extend(extra);
    files
}

fn find_verilator_include() -> Result<PathBuf, String> {
    let output = Command::new("verilator")
        .args(["--getenv", "VERILATOR_ROOT"])
        .output()
        .map_err(|e| format!("verilator: {e}"))?;
    let root = String::from_utf8(output.stdout).map_err(|e| e.to_string())?;
    let include = Path::new(root.trim()).join("include");
    if !output.status.success() || !include.join("verilated.h").is_file() {
        return Err("verilator include not found".into());
    }
    Ok(include)
}
