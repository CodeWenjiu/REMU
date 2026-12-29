use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use remu_harness::{
    MonitorOptions,
    replay::{Event, WaveWindow},
};
use remu_types::Platform;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{CpuOption, Debugger, DebuggerError, RunOptions, RunOutcome};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn digest(path: &Path) -> io::Result<String> {
    let mut hash = Sha256::new();
    let mut file = fs::File::open(path)?;
    let mut buf = [0; 65536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hex(&hash.finalize()))
}

fn executable_digest() -> io::Result<&'static str> {
    static HASH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    if let Some(sha) = HASH.get() {
        return Ok(sha);
    }
    // Cargo may replace the binary while a model is building. The child
    // sha256sum process must read the running simulator's image.
    #[cfg(target_os = "linux")]
    let path = PathBuf::from(format!("/proc/{}/exe", std::process::id()));
    #[cfg(not(target_os = "linux"))]
    let path = std::env::current_exe()?;
    let hash = if cfg!(debug_assertions)
        && let Ok(output) = std::process::Command::new("sha256sum").arg(&path).output()
        && output.status.success()
        && let Some(sha) = output.stdout.get(..64)
        && sha.iter().all(u8::is_ascii_hexdigit)
    {
        String::from_utf8_lossy(sha).into_owned()
    } else {
        digest(&path)?
    };
    Ok(HASH.get_or_init(|| hash))
}

fn identity(cpu: &CpuOption) -> Result<Value, DebuggerError> {
    let bus = &cpu.state.bus;
    let args = cpu.backend_args().map_err(DebuggerError::CommandParse)?;
    let files = bus
        .images()
        .into_iter()
        .chain(bus.mem_base.iter())
        .chain(&bus.mem_addon)
        .chain(&bus.dev_base)
        .chain(&bus.dev_addon)
        .map(|path| {
            digest(path)
                .map(|sha| json!({"path":path,"sha256":sha}))
                .map_err(|e| DebuggerError::CommandParse(format!("{}: {e}", path.display())))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({
        "platform": format!("{:?}",cpu.platform), "isa": format!("{:?}",cpu.isa),
        "reference":cpu.difftest.map(|r|format!("{r:?}")), "init_pc":cpu.state.reg.init_pc,
        "sim_opt":args.iter().collect::<std::collections::BTreeMap<_,_>>(),
        "elf":bus.elf,"firmware":bus.firmware,"app":bus.app,"app_args":bus.app_args,"files":files,
        "memory":format!("{:?}",bus.mem),"devices":format!("{:?}",bus.devices),"seed":null,
    }))
}

struct Replay {
    node: Value,
    events: Vec<Event>,
    mismatch: Value,
}

impl Replay {
    fn load(path: &Path, inputs: &Value) -> Result<Self, String> {
        let read = |p: &Path| fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
        let manifest: Value = serde_json::from_slice(&read(path)?).map_err(|e| e.to_string())?;
        let node = &manifest["nodes"][0];
        if manifest["schema"] != "remu-artifacts/1"
            || manifest["replayable"] != true
            || manifest["nodes"].as_array().map(Vec::len) != Some(1)
        {
            return Err("manifest does not describe a replayable single cosim node".into());
        }
        if &node["inputs"] != inputs {
            return Err(
                "replay input mismatch: check program, reference, devices and model configuration"
                    .into(),
            );
        }
        let exe = executable_digest().map_err(|e| e.to_string())?;
        if manifest["executable_sha256"] != exe {
            return Err("replay executable mismatch".into());
        }
        let checked = |name: &str| -> Result<Vec<u8>, String> {
            let data = read(&path.with_file_name(name))?;
            if manifest["files"][name]["sha256"] != hex(&Sha256::digest(&data)) {
                return Err(format!("replay checksum mismatch: {name}"));
            }
            Ok(data)
        };
        let events = serde_json::from_slice(&checked("inputs.json")?).map_err(|e| e.to_string())?;
        let mismatch = if node["reason"] == "difftest_failure" {
            serde_json::from_slice(&checked("mismatch.json")?).map_err(|e| e.to_string())?
        } else {
            Value::Null
        };
        if !node["model_id"].is_string() || !node["cycles"].is_u64() || !node["digests"].is_array()
        {
            return Err("missing replay identity or boundary".into());
        }
        Ok(Self {
            node: node.clone(),
            events,
            mismatch,
        })
    }

    fn divergence(&self, node: &Value, snapshot: &remu_harness::RunSnapshot) -> Option<String> {
        if let Some(error) = &snapshot.capture.error {
            return Some(error.clone());
        }
        if self.events != snapshot.capture.events {
            return Some(format!(
                "replay diverged after {} input events at cycle {:?}",
                snapshot.capture.events.len(),
                snapshot.cycles
            ));
        }
        for key in [
            "reason",
            "commits",
            "cycles",
            "pc",
            "last_pc",
            "digests",
            "compared",
            "mmio_syncs",
        ] {
            if self.node[key] != node[key] {
                return Some(format!(
                    "replay diverged at commit {} cycle {}: {key} differs",
                    node["commits"], node["cycles"]
                ));
            }
        }
        if snapshot.mismatch.as_ref().unwrap_or(&Value::Null) != &self.mismatch {
            return Some("replay first mismatch differs".into());
        }
        None
    }
}

pub struct Recording {
    reset: bool,
    replay: Option<Replay>,
    id: String,
    root: PathBuf,
    inputs: Vec<Value>,
    startup: Vec<String>,
}

impl RunOptions {
    pub fn recording(
        &self,
        cpus: &[CpuOption],
        startup: &[String],
    ) -> Result<Recording, DebuggerError> {
        let reset = matches!(cpus, [cpu] if cpu.platform == Platform::Cosim
            && cpu.state.bus.elf.is_some()
            && matches!(cpu.backend_args().map_err(DebuggerError::CommandParse)?.get("target"), None | Some("core" | "tile")))
            && matches!(
                startup.join(" ").trim(),
                "continue" | "continue all" | "{ continue }"
            );
        let requested = self.replay.is_some() || self.wave_window.is_some();
        if requested && !reset {
            return Err(DebuggerError::CommandParse(
                "replay and waveform windows require one cosim core/tile ELF and --startup continue"
                    .into(),
            ));
        }
        let enabled = requested
            || self.artifacts.is_some()
            || self.history.is_some()
            || cpus
                .iter()
                .any(|c| c.platform == Platform::Cosim && c.difftest.is_some());
        let id = format!(
            "{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let root = self
            .artifacts
            .clone()
            .unwrap_or_else(|| Path::new("target/runs").join(&id));
        let inputs = if enabled {
            cpus.iter().map(identity).collect::<Result<_, _>>()?
        } else {
            Vec::new()
        };
        let replay = self
            .replay
            .as_deref()
            .map(|path| Replay::load(path, &inputs[0]))
            .transpose()
            .map_err(DebuggerError::CommandParse)?;
        Ok(Recording {
            reset: reset && enabled,
            replay,
            id,
            root,
            inputs,
            startup: startup.to_vec(),
        })
    }
}

impl Recording {
    pub fn configure(
        &self,
        options: &RunOptions,
        debuggers: &mut [Debugger],
    ) -> Result<(), DebuggerError> {
        let mut extra = MonitorOptions {
            reset: self.reset,
            ..Default::default()
        };
        if let Some(replay) = &self.replay {
            extra.expected_model = replay.node["model_id"].as_str().map(str::to_owned);
            extra.events = Some(replay.events.clone());
            extra.max_cycles = replay.node["cycles"].as_u64();
            if replay.node["reason"] == "max_commits" {
                extra.max_commits = replay.node["commits"].as_u64();
            }
            extra.digests = Some(
                serde_json::from_value(replay.node["digests"].clone())
                    .map_err(|e| DebuggerError::CommandParse(e.to_string()))?,
            );
        }
        if self.replay.is_some() && self.root.exists() {
            return Err(DebuggerError::CommandParse(format!(
                "replay requires a new directory: {}",
                self.root.display()
            )));
        }
        if let Some((first, last)) = options.wave_window {
            create_new(&self.root).map_err(|source| DebuggerError::Report {
                path: self.root.clone(),
                source,
            })?;
            extra.wave = Some(WaveWindow {
                path: self.root.join("window.fst"),
                first,
                last,
            });
        }
        options.configure_batch(debuggers, !self.inputs.is_empty(), extra)
    }

    pub fn finish<E: std::fmt::Display + From<DebuggerError>>(
        &self,
        options: &RunOptions,
        debuggers: &[Debugger],
        setup: Duration,
        result: Result<RunOutcome, E>,
    ) -> Result<RunOutcome, E> {
        let failed = result.is_err() || debuggers.iter().any(|d| !d.state().complete());
        if !self.inputs.is_empty()
            && (options.artifacts.is_some()
                || self.replay.is_some()
                || options.wave_window.is_some()
                || failed)
        {
            let error = result.as_ref().err().map(ToString::to_string);
            if let Err(e) = self.save(options, debuggers, setup, error) {
                if !failed {
                    return Err(e.into());
                }
                eprintln!("{e}");
            }
        }
        options.finish(debuggers, setup, result)
    }

    fn save(
        &self,
        options: &RunOptions,
        debuggers: &[Debugger],
        setup: Duration,
        error: Option<String>,
    ) -> Result<(), DebuggerError> {
        let root = &self.root;
        if options.wave_window.is_none() {
            create_new(root).map_err(|e| {
            DebuggerError::CommandParse(format!(
                "{}: {e}, missing manifest.json, commits.jsonl, stats.json and any mismatch.json",
                root.display()
            ))
        })?;
        }
        let mut divergence = None;
        let mut truncated = false;
        let mut missing = Vec::new();
        let mut nodes = Vec::new();
        let mut files = serde_json::Map::new();
        for (node, d) in debuggers.iter().enumerate() {
            let prefix = if debuggers.len() == 1 {
                String::new()
            } else {
                format!("node{node}/")
            };
            let snapshot = d.run_snapshot()?.ok_or(DebuggerError::Disconnected)?;
            let mut write = |name: &str, data: &[u8]| {
                let relative = format!("{prefix}{name}");
                let path = root.join(&relative);
                match fs::create_dir_all(root.join(&prefix)).and_then(|_| fs::write(&path, data)) {
                    Ok(()) => {
                        files.insert(
                            relative,
                            json!({"sha256":hex(&Sha256::digest(data)),"bytes":data.len()}),
                        );
                    }
                    Err(e) => missing.push(format!("{relative}: {e}")),
                }
            };
            truncated |= snapshot.capture.truncated || snapshot.digest_truncated;
            if self.reset {
                write(
                    "inputs.json",
                    &serde_json::to_vec(&snapshot.capture.events).unwrap(),
                );
            }
            if let Some(diff) = &snapshot.mismatch {
                write("mismatch.json", diff.to_string().as_bytes());
            }
            let mut commits = Vec::new();
            for item in &snapshot.history {
                serde_json::to_writer(&mut commits, item).expect("commit serializes");
                commits.push(b'\n');
            }
            write("commits.jsonl", &commits);
            if let Some(stats) = &snapshot.stats {
                write("stats.json", stats.to_string().as_bytes());
            } else {
                missing.push(format!(
                    "{prefix}stats.json: {}",
                    snapshot.stats_error.as_deref().unwrap_or("not started")
                ));
            }
            let mut wave = Value::Null;
            if let Some((first, end)) = options.wave_window {
                let last = end.min(snapshot.cycles.unwrap_or(0));
                let path = root.join("window.fst");
                if last >= first {
                    match digest(&path) {
                        Ok(hash) => {
                            files.insert(
                                "window.fst".into(),
                                json!({"sha256":hash,"bytes":path.metadata().ok().map(|m|m.len())}),
                            );
                        }
                        Err(e) => missing.push(format!("window.fst: {e}")),
                    }
                    let top = if snapshot
                        .model_id
                        .as_deref()
                        .is_some_and(|v| v.starts_with("tile:"))
                    {
                        "NzeaTile"
                    } else {
                        "NzeaCore"
                    };
                    let tick = 2 * (last - first);
                    let query = if top == "NzeaCore" {
                        format!(
                            "pulse_cli value --wave window.fst --scope TOP.NzeaCore.debugger --signals trace_valid,trace_bits_rd_index,trace_bits_rd_value,trace_bits_next_pc --at {tick}t --json"
                        )
                    } else {
                        format!(
                            "pulse_cli value --wave window.fst --scope TOP --signals clock --at {}t --json",
                            tick + 1
                        )
                    };
                    wave = json!({"path":"window.fst","first_cycle":first,"last_cycle":last,"clock":"TOP.clock","edge":"rising","tick_unit":"1ps","sample_origin":0,"top":format!("TOP.{top}"),"first_rising_tick":1,"first_pre_edge_tick":0,"ticks_per_cycle":2,
                        "columns":["commit","cycle","sample"],"samples":snapshot.samples,
                        "pulse":query});
                } else {
                    missing.push("window.fst: run stopped before first cycle".into());
                }
            }
            nodes.push(json!({
                "wave":wave,"digests":snapshot.digests,"digest_interval":256,
                "node":node,"directory":prefix,"inputs":self.inputs[node],"model_id":snapshot.model_id,
                "reason":d.state().reason(),"complete":d.state().complete(),"commits":snapshot.commits,
                "cycles":snapshot.cycles,"pc":snapshot.boundary_pc,"last_pc":snapshot.last_pc,
                "compared":snapshot.compared,"mmio_syncs":snapshot.mmio_syncs,
                "simulation_ms":snapshot.elapsed.as_secs_f64()*1000.0,
            }));
            if let Some(replay) = &self.replay {
                divergence = replay.divergence(&nodes[node], &snapshot);
            }
        }
        let exe = executable_digest()
            .map_err(|e| missing.push(format!("executable SHA-256: {e}")))
            .ok();
        let replayable = self.reset
            && !truncated
            && divergence.is_none()
            && missing.is_empty()
            && matches!(
                nodes[0]["reason"].as_str(),
                Some(
                    "success"
                        | "program_failure"
                        | "difftest_failure"
                        | "max_cycles"
                        | "max_commits"
                )
            );
        let manifest = json!({
            "schema":"remu-artifacts/1", "run_id":self.id, "nodes":nodes,
            "log_truncated":truncated, "replayable":replayable,
            "replay_source":options.replay,"replay_match":self.replay.as_ref().map(|_|divergence.is_none()),"divergence":divergence,
            "inputs_recorded":self.reset.then_some(["DPI device reads"]),"verified":self.replay.as_ref().map(|_|["RTL interrupt transitions","commit digests"]),
            "unsupported":["cross-node ordering","host side effects","asynchronous inputs outside DPI"],
            "complete":divergence.is_none() && error.is_none() && debuggers.iter().all(|d|d.state().complete()),"error":error,
            "executable_sha256":exe,
            "startup":self.startup,"setup_ms":setup.as_secs_f64()*1000.0,
            "replay_cycle_limit":self.replay.as_ref().map(|r|&r.node["cycles"]),"budgets":{"max_commits":options.max_commits,"max_cycles":options.max_cycles,"max_wall_ms":options.max_wall_ms},
            "files":files,"missing":missing});
        let path = root.join("manifest.json");
        fs::write(&path, serde_json::to_vec_pretty(&manifest).unwrap()).map_err(|source| {
            DebuggerError::Report {
                path: path.clone(),
                source,
            }
        })?;
        eprintln!("artifacts: {}", path.display());
        if let Some(e) = divergence {
            if nodes[0]["reason"] != "tool_error" {
                missing.push(e);
            }
        } else if self.replay.is_some() {
            eprintln!("replay matched original stop and retirement digests");
        }
        if !missing.is_empty() {
            return Err(DebuggerError::Incomplete(missing.join("\n")));
        }
        Ok(())
    }
}

fn create_new(root: &Path) -> io::Result<()> {
    if let Some(parent) = root.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::create_dir(root)
}
