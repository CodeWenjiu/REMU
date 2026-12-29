use std::collections::HashMap;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use dlopen2::wrapper::Container;
use nanospinner::Spinner;
use sha2::{Digest, Sha256};

use crate::RtlTarget;
use crate::dpi::COSIM_DPI_OPS;
use crate::ffi::CosimApi;

pub(crate) struct CosimBuild {
    slug: String,
    args: Vec<String>,
}

fn generator_args(
    cpu: &remu_simulator::CpuOption,
    target: &RtlTarget,
) -> Result<Vec<String>, String> {
    let options = cpu.backend_args()?;
    let mut args = std::collections::BTreeMap::new();
    if target.subject().is_none() {
        args.insert(
            "--default-pc".to_string(),
            cpu.state.reg.init_pc.to_string(),
        );
    }
    for (key, value) in options.iter() {
        if matches!(key, "action" | "target" | "watchdog") {
            continue;
        }
        if target.subject().is_some() {
            return Err(format!("{key} cannot be passed to an external subject"));
        }
        let mut flag = String::new();
        for ch in key.chars() {
            if ch.is_ascii_uppercase() {
                flag.push('-');
            }
            flag.push(ch.to_ascii_lowercase());
        }
        if flag == "default-pc" {
            return Err("use node init-pc to set both the RTL and simulator reset PC".into());
        }
        if flag.starts_with('-') || matches!(flag.as_str(), "isa" | "out-dir" | "flow") {
            return Err(format!("reserved cosim generator option {key}"));
        }
        if args.insert(format!("--{flag}"), value.to_owned()).is_some() {
            return Err(format!("duplicate cosim option {key}"));
        }
    }
    Ok(args.into_iter().flat_map(|(k, v)| [k, v]).collect())
}

pub fn validate_options(
    cpu: &remu_simulator::CpuOption,
    require_commits: bool,
) -> Result<(), String> {
    let target: RtlTarget = cpu
        .backend_args()?
        .get("target")
        .unwrap_or("core")
        .parse()?;
    if cpu.isa.base == remu_isa::isa::IsaBase::Rv32Imf && target.subject().is_some() {
        return Err("RV32IMF requires a core or tile with fp_trace".into());
    }
    if require_commits && target.subject().is_some() {
        return Err("--max-commits requires an instruction retirement stream".into());
    }
    generator_args(cpu, &target).map(|_| ())
}

impl CosimBuild {
    pub(crate) fn new(
        cpu: &remu_simulator::CpuOption,
        target: &RtlTarget,
        isa: &str,
    ) -> Result<Self, String> {
        let args = generator_args(cpu, target)?;
        let slug = hash_cosim_sources(target, isa, &args)
            .map_err(|e| format!("fingerprint cosim: {e}"))?;
        Ok(Self { slug, args })
    }

    pub(crate) fn slug(&self) -> &str {
        &self.slug
    }

    pub(crate) fn model_key(&self, target: &str, isa: &str) -> String {
        format!("{target}:{isa}:{}", self.slug)
    }
}

// ---------------------------------------------------------------------------
// Paths
// ---------------------------------------------------------------------------

pub(crate) fn nzea_dir() -> PathBuf {
    let dir = env::var_os("NZEA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| find_workspace_root().join("../nzea"));
    dir.canonicalize().unwrap_or(dir)
}

fn find_workspace_root() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for p in manifest.ancestors() {
        let toml = p.join("Cargo.toml");
        if let Ok(s) = fs::read_to_string(&toml)
            && s.contains("[workspace]")
        {
            return p.to_path_buf();
        }
    }
    manifest
}

pub(crate) fn nzea_just(args: &[&OsStr]) -> Command {
    let nzea = nzea_dir();
    let mut cmd = Command::new("direnv");
    cmd.env("REQUIRE_FLAKE", "1")
        .arg("exec")
        .arg(&nzea)
        .arg("just")
        .arg("--justfile")
        .arg(nzea.join("justfile"))
        .args(args)
        .current_dir(find_workspace_root());
    cmd
}

fn so_dir(target: &str, isa: &str, slug: &str) -> PathBuf {
    find_workspace_root()
        .join("target")
        .join("remu-so")
        .join("cosim")
        .join(target)
        .join(isa)
        .join(slug)
}

fn so_path(target: &str, isa: &str, slug: &str) -> PathBuf {
    so_dir(target, isa, slug).join("libcosim.so")
}

fn stamp_path(target: &str, isa: &str, slug: &str) -> PathBuf {
    so_dir(target, isa, slug).join("libcosim.stamp")
}

pub(crate) fn verilog_dir(target: &str, isa: &str, slug: &str) -> PathBuf {
    so_dir(target, isa, slug).join("verilog")
}

fn build_dir(target: &str, isa: &str, slug: &str) -> PathBuf {
    so_dir(target, isa, slug).join("verilator_build")
}

fn wrapper_obj(target: &str, isa: &str, slug: &str) -> PathBuf {
    so_dir(target, isa, slug).join("cosim_wrapper.o")
}

// ---------------------------------------------------------------------------
// Source hash (per combination)
// ---------------------------------------------------------------------------

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hash_cosim_sources(target: &RtlTarget, isa: &str, args: &[String]) -> io::Result<String> {
    let mut hasher = Sha256::new();
    hash_generator_sources(&mut hasher, &nzea_dir())?;
    for tool in ["verilator", "g++", "make"] {
        let output = Command::new(tool).arg("--version").output()?;
        if !output.status.success() {
            return Err(io::Error::other(format!("cannot identify {tool}")));
        }
        hasher.update(Sha256::digest(output.stdout));
    }
    for name in ["CC", "CXX", "CXXFLAGS", "LDFLAGS", "VERILATOR_ROOT"] {
        hasher.update(Sha256::digest(
            env::var_os(name).unwrap_or_default().as_encoded_bytes(),
        ));
    }
    hasher.update(include_bytes!("runtime.rs"));
    hasher.update(include_bytes!("dpi.rs"));
    if isa == "riscv32imf" {
        hasher.update(include_bytes!("../c_src/fp_trace.sv"));
    }
    hasher.update(include_bytes!("ffi.rs"));
    hasher.update(fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("c_src/cosim_wrapper.cpp"),
    )?);
    if let Some(dir) = target.subject_dir() {
        hash_dir_files(&mut hasher, &dir)?;
    }
    for part in [target.as_str(), isa]
        .into_iter()
        .chain(args.iter().map(String::as_str))
    {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part.as_bytes());
    }
    Ok(hex(&hasher.finalize()))
}

fn hash_generator_sources(hasher: &mut Sha256, nzea: &Path) -> io::Result<()> {
    for file in [
        "Cargo.toml",
        "Cargo.lock",
        "justfile",
        "flake.lock",
        "flake.nix",
    ] {
        let path = nzea.join(file);
        let bytes = fs::read(&path)
            .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
        hasher.update(Sha256::digest(bytes));
    }
    for dir in ["crates/nzea", "crates/nzea_macro", "crates/rtl"] {
        hash_source_tree(hasher, nzea, Path::new(dir))?;
    }
    Ok(())
}

fn hash_source_tree(hasher: &mut Sha256, root: &Path, dir: &Path) -> io::Result<()> {
    let path = root.join(dir);
    let mut entries: Vec<_> = fs::read_dir(&path)
        .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?
        .collect::<io::Result<_>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name();
        if name.to_str().is_some_and(|n| {
            matches!(
                n,
                ".git" | "target" | "out" | "build" | ".direnv" | ".sccache"
            )
        }) {
            continue;
        }
        // `DirEntry::file_type` does not follow symlinks. `.direnv/flake-inputs`
        // links into the Nix store; following it turns this walk into a
        // multi-gigabyte traversal.
        let file_type = entry.file_type()?;
        let path = dir.join(&name);
        if file_type.is_dir() {
            hash_source_tree(hasher, root, &path)?;
        } else if file_type.is_file()
            && (name == "Cargo.toml"
                || matches!(
                    path.extension().and_then(OsStr::to_str),
                    Some("rs" | "sv" | "svh" | "v" | "vh" | "nu")
                ))
        {
            hasher.update(path.as_os_str().as_encoded_bytes());
            hasher.update(Sha256::digest(fs::read(entry.path())?));
        }
    }
    Ok(())
}

/// Hash the files a subject is described by (its TOML, file list, adapter and
/// stats declaration). The external checkout is pinned by `subject.toml`'s
/// commit instead of being read file by file.
fn hash_dir_files(hasher: &mut Sha256, dir: &Path) -> io::Result<()> {
    let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<io::Result<_>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        if !entry.file_type()?.is_file() {
            continue;
        }
        let hashable = path
            .extension()
            .is_some_and(|e| e == "toml" || e == "f" || e == "sv" || e == "svh");
        if hashable {
            hasher.update(path.file_name().unwrap_or_default().as_encoded_bytes());
            hasher.update(&fs::read(&path)?);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Build libcosim.so for one (target, isa)
// ---------------------------------------------------------------------------

fn build_cosim_so(
    target: &RtlTarget,
    isa_str: &str,
    xlen: u32,
    build: &CosimBuild,
) -> Result<(), String> {
    let t = target.as_str();
    let slug = build.slug();
    let top_module = target.top_module();
    let nzea = nzea_dir();
    let so_d = so_dir(t, isa_str, slug);
    let vlog = verilog_dir(t, isa_str, slug);
    let v_build = build_dir(t, isa_str, slug);
    let prefix = format!("VTop_{t}_{isa_str}_{}", &slug[..16]);

    fs::create_dir_all(&so_d).map_err(|e| format!("mkdir: {e}"))?;

    let mut spinner = StepSpinner::new(4, format!("generating Verilog {t}:{isa_str}..."));

    // --- Step 1: just dump (Verilog generation) ---
    let justfile = nzea.join("justfile");
    if !justfile.exists() {
        spinner.fail(format!("justfile not found at {}", justfile.display()));
        return Err("build failed".into());
    }

    match target.subject() {
        Some(subject) => {
            if subject.isa != isa_str {
                return Err(format!(
                    "subject {} is built for {}, not {isa_str}",
                    subject.name, subject.isa
                ));
            }
            // `just subject` assembles the adapter and the shared boundary RTL
            // into `build/subject/<name>`; the build keeps a copy, so this
            // target's Verilog sits beside its .so like any other target's.
            let mut assemble = nzea_just(&[OsStr::new("subject"), OsStr::new(&subject.name)]);
            run_silent(&mut assemble, &format!("just subject {}", subject.name))?;
            let assembled = nzea.join("build").join("subject").join(&subject.name);
            copy_tree(&assembled, &vlog)?;
        }
        None => {
            let mut dump = nzea_just(&[OsStr::new("dump")]);
            dump.args(["--target", t, "--isa", isa_str, "--out-dir"])
                .arg(&vlog)
                .args(&build.args);
            run_silent(&mut dump, &format!("nzea dump {t}:{isa_str}"))?;
        }
    }
    spinner.inc(format!("building model {t}:{isa_str}..."));

    // --- Step 2: verilator --cc --build ---
    fs::create_dir_all(&v_build).map_err(|e| format!("mkdir verilator_build: {e}"))?;

    let cc = env::var("CC").unwrap_or_else(|_| "gcc".to_string());
    let cxx = env::var("CXX").unwrap_or_else(|_| "g++".to_string());
    let ccache_cc = format!("ccache {cc}");
    let ccache_cxx = format!("ccache {cxx}");

    let verilog_rel = "verilog";
    let filelist = vlog.join("filelist.f");
    let sv_files: Vec<String> = if filelist.exists() {
        let listed: Vec<String> = fs::read_to_string(&filelist)
            .unwrap_or_default()
            .lines()
            .map(|s| s.trim().to_string())
            .filter(|s| s.ends_with(".sv"))
            .map(|s| format!("{verilog_rel}/{s}"))
            .collect();
        if !listed.is_empty() {
            listed
        } else {
            vec![format!("{verilog_rel}/{top_module}.sv")]
        }
    } else {
        vec![format!("{verilog_rel}/{top_module}.sv")]
    };

    // Append firtool memory init files
    let files = append_memory_inits(&vlog, verilog_rel, sv_files);
    let makeflags = format!("CC=\"{ccache_cc}\" CXX=\"{ccache_cxx}\"");
    let mut include = std::ffi::OsString::from("-I");
    include.push(&vlog);

    let mut vcmd = Command::new("verilator");
    vcmd.current_dir(&so_d)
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

    // --- Step 3: compile wrapper ---
    let wrapper_cc = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("c_src/cosim_wrapper.cpp");
    let wrapper_o = wrapper_obj(t, isa_str, slug);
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
        .arg(format!(
            "-DCOSIM_MODEL_KEY=\"{}\"",
            build.model_key(t, isa_str)
        ))
        .arg(format!("-DCOSIM_XLEN={xlen}"));

    run_silent(&mut wcmd, &format!("wrapper compile {t}:{isa_str}"))?;
    spinner.inc(format!("linking {t}:{isa_str}..."));

    // --- Step 4: link .so ---
    let so = so_path(t, isa_str, slug);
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

// ---------------------------------------------------------------------------
// One loaded library per model fingerprint.
// ---------------------------------------------------------------------------

static COSIM_CACHE: Mutex<Option<HashMap<String, Box<Container<CosimApi>>>>> = Mutex::new(None);

/// Ensure the cosim .so for the given combination is built and loaded.
pub(crate) fn ensure_cosim_loaded(
    target: &RtlTarget,
    isa_str: &str,
    xlen: u32,
    build: &CosimBuild,
) -> Result<(), String> {
    let key = build.model_key(target.as_str(), isa_str);
    let mut cache = COSIM_CACHE.lock().map_err(|e| format!("lock: {e}"))?;
    if cache.is_none() {
        *cache = Some(HashMap::new());
    }
    let map = cache.as_mut().unwrap();

    if !map.contains_key(&key) {
        let t = target.as_str();
        let slug = build.slug();
        let so = so_path(t, isa_str, slug);
        let stamp = stamp_path(t, isa_str, slug);

        fs::create_dir_all(so.parent().unwrap()).map_err(|e| e.to_string())?;
        let lock = fs::File::create(so.with_extension("lock")).map_err(|e| e.to_string())?;
        lock.lock().map_err(|e| e.to_string())?;
        let digest = || fs::read(&so).map(|bytes| hex(&Sha256::digest(bytes)));
        let stored = fs::read_to_string(&stamp).unwrap_or_default();
        let fresh = !stored.is_empty() && digest().is_ok_and(|sha| sha == stored);
        if !fresh {
            if stamp.exists() {
                fs::remove_file(&stamp).map_err(|e| e.to_string())?;
            }
            build_cosim_so(target, isa_str, xlen, build)?;
            if hash_cosim_sources(target, isa_str, &build.args).map_err(|e| e.to_string())? != slug
            {
                return Err("cosim sources changed during build".into());
            }
        }
        let sha = if fresh {
            stored
        } else {
            digest().map_err(|e| e.to_string())?
        };
        eprintln!(
            "cosim model={key} cache={} args={:?} library={} sha256={sha}",
            if fresh { "hit" } else { "rebuild" },
            build.args,
            so.display()
        );
        let cont: Container<CosimApi> =
            unsafe { Container::load(&so).map_err(|e| format!("dlopen {}: {e}", so.display()))? };
        // Inject the DPI entry points before the model can execute; the shared
        // object deliberately has no undefined host symbols.
        unsafe { cont.set_dpi_ops(&COSIM_DPI_OPS) };
        if !fresh {
            fs::write(&stamp, sha).map_err(|e| e.to_string())?;
        }
        map.insert(key.clone(), Box::new(cont));
    } else {
        eprintln!("cosim model={key} cache=memory args={:?}", build.args);
    }

    Ok(())
}

/// Get the cached function table for a combination.
/// Panics if `ensure_cosim_loaded` wasn't called first.
pub(crate) fn get_cosim_fns(
    target: &str,
    isa_str: &str,
    build: &CosimBuild,
) -> &'static Container<CosimApi> {
    let key = build.model_key(target, isa_str);
    let cache = COSIM_CACHE.lock().expect("cosim cache lock");
    let map = cache.as_ref().expect("cosim cache not initialized");
    // Safety: entries are boxed (a rehash cannot move them) and the map is
    // never freed (static Mutex), so references are 'static.
    let ptr: *const Container<CosimApi> = &**map
        .get(&key)
        .expect("cosim not loaded for this combination");
    unsafe { &*ptr }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

struct StepSpinner {
    handle: nanospinner::SpinnerHandle,
    step: u64,
    total: u64,
}

impl StepSpinner {
    fn new(total: u64, msg: impl Into<String>) -> Self {
        let s = Spinner::new(&format!("[1/{total}] {}", msg.into()));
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
    fn fail(self, msg: impl Into<String>) {
        let _ = writeln!(io::stderr(), "{}", msg.into());
        self.handle.stop();
    }
}

/// Replace `dst` with a copy of `src` (one flat directory, as assembled).
fn copy_tree(src: &Path, dst: &Path) -> Result<(), String> {
    if dst.exists() {
        fs::remove_dir_all(dst).map_err(|e| format!("rm {}: {e}", dst.display()))?;
    }
    fs::create_dir_all(dst).map_err(|e| format!("mkdir {}: {e}", dst.display()))?;
    let entries = fs::read_dir(src).map_err(|e| format!("read {}: {e}", src.display()))?;
    for entry in entries.flatten() {
        let from = entry.path();
        if from.is_file() {
            let to = dst.join(entry.file_name());
            fs::copy(&from, &to)
                .map_err(|e| format!("copy {} -> {}: {e}", from.display(), to.display()))?;
        }
    }
    Ok(())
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
    if let Ok(root) = env::var("VERILATOR_ROOT") {
        let inc = PathBuf::from(&root).join("include");
        if inc.exists() {
            return Ok(inc);
        }
    }
    if let Ok(path_env) = env::var("PATH") {
        for p in env::split_paths(&path_env) {
            let exe = p.join("verilator");
            if exe.is_file() {
                if let Ok(exe_canon) = fs::canonicalize(&exe) {
                    if let Some(prefix) = exe_canon.parent().and_then(|p| p.parent()) {
                        for cand in [
                            prefix.join("share").join("verilator").join("include"),
                            prefix.join("include"),
                        ] {
                            if cand.exists() {
                                return Ok(cand);
                            }
                        }
                    }
                }
            }
        }
    }
    for cand in [
        PathBuf::from("/usr/share/verilator/include"),
        PathBuf::from("/usr/local/share/verilator/include"),
    ] {
        if cand.exists() {
            return Ok(cand);
        }
    }
    Err("verilator include not found".into())
}

/// Run a command silently; on failure, print its stderr and return an error.
fn run_silent(cmd: &mut Command, label: &str) -> Result<(), String> {
    let output = cmd.output().map_err(|e| format!("{label}: {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stderr_tail = stderr
        .lines()
        .rev()
        .take(20)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join("\n");
    let _ = writeln!(
        io::stderr(),
        "\n--- {label} stderr (last 20 lines) ---\n{stderr_tail}"
    );
    Err(format!("{label} failed"))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn forwards_generator_arguments_in_stable_order() {
        let args = |raw: &[&str]| {
            generator_args(
                &remu_simulator::CpuOption {
                    sim_opt: raw.iter().map(|s| s.parse().unwrap()).collect(),
                    ..Default::default()
                },
                &RtlTarget::Core,
            )
        };
        let a = args(&["lsqDepth=8", "watchdog=3x5", "bpu=bimodal:64:16+ras:8"]).unwrap();
        assert_eq!(
            a,
            [
                "--bpu",
                "bimodal:64:16+ras:8",
                "--default-pc",
                "2147483648",
                "--lsq-depth",
                "8"
            ]
        );
        assert_eq!(
            a,
            args(&["bpu=bimodal:64:16+ras:8", "lsq-depth=8"]).unwrap()
        );
        assert!(args(&["lsqDepth=8", "lsq-depth=4"]).is_err());
        assert!(args(&["outDir=elsewhere"]).is_err());
        assert_eq!(
            args(&["future=a b=c"]).unwrap(),
            ["--default-pc", "2147483648", "--future", "a b=c"]
        );
    }

    #[test]
    fn generator_fingerprint_tracks_rtl_inputs_across_checkouts() {
        let root = env::temp_dir().join(format!("remu-cosim-cargo-{}", std::process::id()));
        for dir in ["rtl/cli/src", "nzea/dsl", "nzea_macro", "pulse"] {
            fs::create_dir_all(root.join("crates").join(dir)).unwrap();
        }
        for file in [
            "Cargo.toml",
            "Cargo.lock",
            "justfile",
            "flake.lock",
            "flake.nix",
        ] {
            fs::write(root.join(file), "").unwrap();
        }
        let fingerprint = |dir: &Path| {
            let mut hasher = Sha256::new();
            hash_generator_sources(&mut hasher, dir).unwrap();
            hasher.finalize()
        };
        for file in [
            "crates/rtl/cli/src/main.rs",
            "crates/rtl/cli/Cargo.toml",
            "crates/rtl/cli/src/dpi.sv",
            "crates/nzea/dsl/lib.rs",
            "crates/nzea_macro/lib.rs",
            "Cargo.lock",
        ] {
            fs::write(root.join(file), "original").unwrap();
            let before = fingerprint(&root);
            fs::write(root.join(file), "changed").unwrap();
            assert_ne!(before, fingerprint(&root), "{file}");
        }
        let before = fingerprint(&root);
        fs::write(root.join("crates/pulse/main.rs"), "unrelated").unwrap();
        let moved = root.with_extension("moved");
        fs::rename(&root, &moved).unwrap();
        assert_eq!(before, fingerprint(&moved));
        fs::remove_dir_all(moved).unwrap();
    }

    #[test]
    fn hash_ignores_symlinked_directories() {
        use std::os::unix::fs::symlink;

        let base = std::env::temp_dir().join(format!("remu-cosim-hash-{}", std::process::id()));
        let root = base.join("root");
        let outside = base.join("outside");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(root.join("src/a.rs"), b"struct A;").unwrap();
        fs::write(outside.join("b.rs"), b"struct B;").unwrap();
        symlink(&outside, root.join("link")).unwrap();

        let mut before = Sha256::new();
        hash_source_tree(&mut before, &root, Path::new("")).unwrap();

        fs::write(outside.join("b.rs"), b"struct C;").unwrap();
        let mut after = Sha256::new();
        hash_source_tree(&mut after, &root, Path::new("")).unwrap();

        let original = before.finalize();
        assert_eq!(original, after.finalize());
        fs::write(root.join("src/a.rs"), b"struct D;").unwrap();
        let mut changed = Sha256::new();
        hash_source_tree(&mut changed, &root, Path::new("")).unwrap();
        assert_ne!(original, changed.finalize());
        fs::remove_dir_all(&base).unwrap();
    }
}
