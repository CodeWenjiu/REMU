//! Lazy build & load of libnzea.so per (platform, isa) combination at runtime.
//!
//! Each combination has its own hash, build artifact directory, and .so.
//! The .so is built on first use and cached; subsequent calls with the same
//! (platform, isa) reuse the cached library handle + symbol table.
//!
//! Directory layout:
//!   target/remu-so/nzea/<platform>/<isa>/libnzea.so
//!   target/remu-so/nzea/<platform>/<isa>/libnzea.stamp
//!   target/remu-so/nzea/<platform>/<isa>/verilator_build/
//!   target/remu-so/nzea/<platform>/<isa>/verilog/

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

use crate::NzeaTarget;
use crate::dpi::NZEA_DPI_OPS;
use crate::nzea_ffi::NzeaApi;

/// The RTL-affecting build choices: one cache geometry per side, or none.
/// `slug` names the build's own cache directory; empty means the target's
/// baseline, which keeps the pre-existing directory layout.
#[derive(Clone, Default)]
pub(crate) struct NzeaBuild {
    slug: String,
    icache: Option<String>,
    dcache: Option<String>,
}

impl NzeaBuild {
    pub(crate) fn new(icache: Option<String>, dcache: Option<String>) -> Self {
        let slug = if icache.is_none() && dcache.is_none() {
            String::new()
        } else {
            let side = |value: &Option<String>| {
                value
                    .as_deref()
                    .map(|s| {
                        s.chars()
                            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                            .collect::<String>()
                    })
                    .unwrap_or_else(|| "default".to_string())
            };
            format!("icache-{}-dcache-{}", side(&icache), side(&dcache))
        };
        Self {
            slug,
            icache,
            dcache,
        }
    }

    pub(crate) fn slug(&self) -> &str {
        &self.slug
    }

    pub(crate) fn is_baseline(&self) -> bool {
        self.slug.is_empty()
    }

    pub(crate) fn model_key(&self, target: &str, isa: &str) -> String {
        if self.slug.is_empty() {
            format!("{target}:{isa}")
        } else {
            format!("{target}:{isa}:{}", self.slug)
        }
    }
}

// ---------------------------------------------------------------------------
// Paths
// ---------------------------------------------------------------------------

pub(crate) fn nzea_dir() -> PathBuf {
    let ws = find_workspace_root();
    env::var("NZEA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| ws.join("..").join("nzea"))
        .canonicalize()
        .unwrap_or_else(|_| ws.join("..").join("nzea"))
}

fn find_workspace_root() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for p in manifest.ancestors() {
        let toml = p.join("Cargo.toml");
        if let Ok(s) = fs::read_to_string(&toml) {
            if s.contains("[workspace]") {
                return p.to_path_buf();
            }
        }
    }
    manifest
}

/// The nzea `just` entry point, addressed the same way for every recipe: run
/// `<nzea-dir>/justfile` through nzea's own dev shell, from this workspace root.
/// (`dump` for the RTL, `probe` for the board.)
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
    let base = find_workspace_root()
        .join("target")
        .join("remu-so")
        .join("nzea")
        .join(target)
        .join(isa);
    if slug.is_empty() { base } else { base.join(slug) }
}

fn so_path(target: &str, isa: &str, slug: &str) -> PathBuf {
    so_dir(target, isa, slug).join("libnzea.so")
}

fn stamp_path(target: &str, isa: &str, slug: &str) -> PathBuf {
    so_dir(target, isa, slug).join("libnzea.stamp")
}

pub(crate) fn verilog_dir(target: &str, isa: &str, slug: &str) -> PathBuf {
    so_dir(target, isa, slug).join(format!("nzea-verilog/{target}/{isa}"))
}

fn build_dir(target: &str, isa: &str, slug: &str) -> PathBuf {
    so_dir(target, isa, slug).join("verilator_build")
}

fn wrapper_obj(target: &str, isa: &str, slug: &str) -> PathBuf {
    so_dir(target, isa, slug).join("nzea_wrapper.o")
}

// ---------------------------------------------------------------------------
// Source hash (per combination)
// ---------------------------------------------------------------------------

fn hash_nzea_sources(target: &NzeaTarget, isa: &str, slug: &str) -> String {
    let mut hasher = Sha256::new();
    let nzea = nzea_dir();

    // Hash all .scala files
    hash_scala_files(&mut hasher, &nzea).ok();

    // Hash the justfile
    if let Ok(data) = fs::read(nzea.join("justfile")) {
        hasher.update(&data);
    }

    // Hash wrapper sources
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for f in ["c_src/nzea_wrapper.cpp"] {
        let p = manifest.join(f);
        if let Ok(data) = fs::read(&p) {
            hasher.update(&data);
        }
    }

    // A subject's RTL is not generated from the Scala tree: its own description
    // and adapter are what this build is made of.
    if let Some(dir) = target.subject_dir() {
        hash_dir_files(&mut hasher, &dir).ok();
    }

    // Include target and isa in the hash (different ISAs produce different Verilog)
    hasher.update(target.as_str().as_bytes());
    hasher.update(isa.as_bytes());
    hasher.update(slug.as_bytes());

    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>()
}

fn hash_scala_files(hasher: &mut Sha256, dir: &Path) -> io::Result<()> {
    let mut entries: Vec<_> = fs::read_dir(dir)?.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name();
        if name.to_str().is_some_and(|n| n == ".git" || n == "target") {
            continue;
        }
        // `DirEntry::file_type` does not follow symlinks. `.direnv/flake-inputs`
        // links into the Nix store; following it turns this walk into a
        // multi-gigabyte traversal.
        let file_type = entry.file_type()?;
        let path = entry.path();
        if file_type.is_dir() {
            hash_scala_files(hasher, &path)?;
        } else if file_type.is_file() && path.extension().is_some_and(|e| e == "scala") {
            hasher.update(&fs::read(&path)?);
        }
    }
    Ok(())
}

/// Hash the files a subject is described by (its TOML, file list, adapter and
/// stats declaration). The external checkout is pinned by `subject.toml`'s
/// commit instead of being read file by file.
fn hash_dir_files(hasher: &mut Sha256, dir: &Path) -> io::Result<()> {
    let mut entries: Vec<_> = fs::read_dir(dir)?.filter_map(|e| e.ok()).collect();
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
// Build libnzea.so for one (target, isa)
// ---------------------------------------------------------------------------

fn build_nzea_so(
    target: &NzeaTarget,
    isa_str: &str,
    xlen: u32,
    build: &NzeaBuild,
) -> Result<(), String> {
    let t = target.as_str();
    let slug = build.slug();
    let top_module = target.top_module();
    let nzea = nzea_dir();
    let so_d = so_dir(t, isa_str, slug);
    let vlog = verilog_dir(t, isa_str, slug);
    let v_build = build_dir(t, isa_str, slug);
    let prefix = format!(
        "VTop_{t}_{isa_str}{}",
        if slug.is_empty() {
            String::new()
        } else {
            format!("_{}", slug.replace('-', "_"))
        }
    );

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
            let mut dump = nzea_just(&[
                OsStr::new("dump"),
                OsStr::new("--target"),
                OsStr::new(t),
                OsStr::new("--isa"),
                OsStr::new(isa_str),
                OsStr::new("--outDir"),
                vlog.as_os_str(),
            ]);

            for (flag, value) in [("--icache", &build.icache), ("--dcache", &build.dcache)] {
                if let Some(value) = value {
                    dump.args([flag, value]);
                }
            }

            run_silent(&mut dump, &format!("just dump {t}:{isa_str}"))?;
        }
    }
    spinner.inc(format!("building model {t}:{isa_str}..."));

    // --- Step 2: verilator --cc --build ---
    fs::create_dir_all(&v_build).map_err(|e| format!("mkdir verilator_build: {e}"))?;

    let cc = env::var("CC").unwrap_or_else(|_| "gcc".to_string());
    let cxx = env::var("CXX").unwrap_or_else(|_| "g++".to_string());
    let ccache_cc = format!("ccache {cc}");
    let ccache_cxx = format!("ccache {cxx}");

    let verilog_rel = format!("nzea-verilog/{t}/{isa_str}");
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
    let files = append_memory_inits(&vlog, &verilog_rel, sv_files);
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

    run_silent(&mut vcmd, &format!("verilator {t}:{isa_str}"))?;
    spinner.inc(format!("compiling wrapper {t}:{isa_str}..."));

    // --- Step 3: compile wrapper ---
    let wrapper_cc = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("c_src/nzea_wrapper.cpp");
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
        .arg(format!("-DNZEA_MODEL_H=\"{prefix}.h\""))
        .arg(format!("-DNZEA_MODEL_TYPE={prefix}"))
        .arg(format!(
            "-DNZEA_MODEL_KEY=\"{}\"",
            build.model_key(t, isa_str)
        ))
        .arg(format!("-DNZEA_XLEN={xlen}"));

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

    // Write stamp
    let hash = hash_nzea_sources(target, isa_str, slug);
    fs::write(stamp_path(t, isa_str, slug), &hash).map_err(|e| format!("write stamp: {e}"))?;

    spinner.done();
    Ok(())
}

// ---------------------------------------------------------------------------
// Cache: one (target, isa) → NzeaApi (Container keeps .so + symbols together)
// ---------------------------------------------------------------------------

static NZEA_CACHE: Mutex<Option<HashMap<String, Box<Container<NzeaApi>>>>> = Mutex::new(None);

/// Ensure the nzea .so for the given combination is built and loaded.
pub(crate) fn ensure_nzea_loaded(
    target: &NzeaTarget,
    isa_str: &str,
    xlen: u32,
    build: &NzeaBuild,
) -> Result<(), String> {
    let key = build.model_key(target.as_str(), isa_str);
    let mut cache = NZEA_CACHE.lock().map_err(|e| format!("lock: {e}"))?;
    if cache.is_none() {
        *cache = Some(HashMap::new());
    }
    let map = cache.as_mut().unwrap();

    if !map.contains_key(&key) {
        let t = target.as_str();
        let slug = build.slug();
        let so = so_path(t, isa_str, slug);
        let stamp = stamp_path(t, isa_str, slug);

        let fresh = so.exists() && stamp.exists() && {
            let stored = fs::read_to_string(&stamp).unwrap_or_default();
            stored == hash_nzea_sources(target, isa_str, slug)
        };

        if !fresh {
            build_nzea_so(target, isa_str, xlen, build)?;
        }

        let cont: Container<NzeaApi> =
            unsafe { Container::load(&so).map_err(|e| format!("dlopen {}: {e}", so.display()))? };
        // Inject the DPI entry points before the model can execute; the shared
        // object deliberately has no undefined host symbols.
        unsafe { cont.set_dpi_ops(&NZEA_DPI_OPS) };
        map.insert(key.clone(), Box::new(cont));
    }

    Ok(())
}

/// Get the cached function table for a combination.
/// Panics if `ensure_nzea_loaded` wasn't called first.
pub(crate) fn get_nzea_fns(
    target: &str,
    isa_str: &str,
    build: &NzeaBuild,
) -> &'static Container<NzeaApi> {
    let key = build.model_key(target, isa_str);
    let cache = NZEA_CACHE.lock().expect("nzea cache lock");
    let map = cache.as_ref().expect("nzea cache not initialized");
    // Safety: entries are boxed (a rehash cannot move them) and the map is
    // never freed (static Mutex), so references are 'static.
    let ptr: *const Container<NzeaApi> =
        &**map.get(&key).expect("nzea not loaded for this combination");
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
    fn hash_ignores_symlinked_directories() {
        use std::os::unix::fs::symlink;

        let base = std::env::temp_dir().join(format!("remu-nzea-hash-{}", std::process::id()));
        let root = base.join("root");
        let outside = base.join("outside");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(root.join("src/a.scala"), b"class A").unwrap();
        fs::write(outside.join("b.scala"), b"class B").unwrap();
        symlink(&outside, root.join("link")).unwrap();

        let mut before = Sha256::new();
        hash_scala_files(&mut before, &root).unwrap();

        fs::write(outside.join("b.scala"), b"class C").unwrap();
        let mut after = Sha256::new();
        hash_scala_files(&mut after, &root).unwrap();

        assert_eq!(before.finalize(), after.finalize());
        fs::remove_dir_all(&base).unwrap();
    }
}
