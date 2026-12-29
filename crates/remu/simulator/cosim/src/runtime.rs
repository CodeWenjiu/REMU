use std::collections::HashMap;
use std::io::{self, Write};
use std::process::Command;
use std::sync::{Arc, LazyLock, Mutex};

use dlopen2::wrapper::Container;
use remu_simulator::{replay::WaveMetadata, workspace_root};

use crate::{RtlTarget, dpi::COSIM_DPI_OPS, ffi::CosimApi, stat_schema::Stats};

remu_macro::mod_prv!(cache, generate, native);

pub(crate) struct LoadedModel {
    pub(crate) key: String,
    pub(crate) fns: Container<CosimApi>,
    pub(crate) wave: WaveMetadata,
    pub(crate) stats: Stats,
}

static COSIM_CACHE: LazyLock<Mutex<HashMap<String, Arc<LoadedModel>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(crate) fn load_cosim(
    target: &RtlTarget,
    isa: &str,
    xlen: u32,
    args: &[String],
) -> Result<Arc<LoadedModel>, String> {
    let t = target.as_str();
    let root = workspace_root()
        .join("target/remu-so/cosim")
        .join(t)
        .join(isa);
    let rtl = cache::materialize(
        &root.join("rtl"),
        || generate::fingerprint(target, isa, args),
        generate::digest,
        |dir, _| generate::emit(target, isa, args, dir),
    )?;
    let model_key = |id: &str| format!("{t}:{isa}:{id}:{}", rtl.digest);
    let library = cache::materialize(
        &root.join("native"),
        || native::fingerprint(target, isa, xlen, &rtl.digest),
        native::digest,
        |dir, id| {
            native::compile(target, isa, xlen, &rtl.dir, dir, &model_key(id))?;
            if generate::digest(&rtl.dir).map_err(|e| e.to_string())? != rtl.digest {
                return Err("RTL changed during native build".into());
            }
            Ok(())
        },
    )?;
    let key = model_key(&library.id);
    let mut cache = COSIM_CACHE.lock().map_err(|e| format!("lock: {e}"))?;
    if let Some(model) = cache.get(&key) {
        eprintln!("cosim model={key} cache=memory args={args:?}");
        return Ok(Arc::clone(model));
    }
    let so = library.dir.join(native::LIBRARY);
    let status = |hit| if hit { "hit" } else { "rebuild" };
    eprintln!(
        "cosim model={key} cache={} generation={} args={args:?} library={} sha256={}",
        status(library.hit),
        status(rtl.hit),
        so.display(),
        library.digest,
    );
    // Safety: the wrapper and DPI table are built together for this ABI.
    let fns: Container<CosimApi> =
        unsafe { Container::load(&so).map_err(|e| format!("dlopen {}: {e}", so.display()))? };
    unsafe { fns.set_dpi_ops(&COSIM_DPI_OPS) };
    let verilog = rtl.dir.join("verilog");
    let trace = verilog.join(nzea_trace::FILE);
    let wave = WaveMetadata {
        top: format!("TOP.{}", target.top_module()),
        trace: trace.is_file().then_some(trace),
        clock: "TOP.clock",
        tick_unit: "1ps",
        first_pre_edge_tick: 0,
        first_rising_tick: 1,
        ticks_per_cycle: 2,
    };
    let model = Arc::new(LoadedModel {
        key: key.clone(),
        fns,
        wave,
        stats: Stats::load(&verilog, target.top_module()),
    });
    cache.insert(key, Arc::clone(&model));
    Ok(model)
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
