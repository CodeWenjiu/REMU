use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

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

pub struct Recording {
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
        let enabled = self.artifacts.is_some()
            || self.history.is_some()
            || cpus
                .iter()
                .any(|c| c.platform == Platform::Nzea && c.difftest.is_some());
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
        Ok(Recording {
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
        options.configure_batch(debuggers, !self.inputs.is_empty())
    }

    pub fn finish<E: std::fmt::Display + From<DebuggerError>>(
        &self,
        options: &RunOptions,
        debuggers: &[Debugger],
        setup: Duration,
        result: Result<RunOutcome, E>,
    ) -> Result<RunOutcome, E> {
        let failed = result.is_err() || debuggers.iter().any(|d| !d.state().complete());
        if !self.inputs.is_empty() && (options.artifacts.is_some() || failed) {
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
        create_new(root).map_err(|e| {
            DebuggerError::CommandParse(format!(
                "{}: {e}, missing manifest.json, commits.jsonl, stats.json and any mismatch.json",
                root.display()
            ))
        })?;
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
            nodes.push(json!({
                "node":node,"directory":prefix,"inputs":self.inputs[node],"model_id":snapshot.model_id,
                "reason":d.state().reason(),"complete":d.state().complete(),"commits":snapshot.commits,
                "cycles":snapshot.cycles,"pc":snapshot.boundary_pc,"last_pc":snapshot.last_pc,
                "compared":snapshot.compared,"mmio_syncs":snapshot.mmio_syncs,
                "simulation_ms":snapshot.elapsed.as_secs_f64()*1000.0,
            }));
        }
        let manifest = json!({"schema":"remu-artifacts/1","run_id":self.id,"nodes":nodes,
            "complete":error.is_none() && debuggers.iter().all(|d|d.state().complete()),"error":error,
            "executable_sha256": std::env::current_exe().and_then(|path|digest(&path)).ok(),
            "startup":self.startup,"setup_ms":setup.as_secs_f64()*1000.0,
            "budgets":{"max_commits":options.max_commits,"max_cycles":options.max_cycles,"max_wall_ms":options.max_wall_ms},
            "files":files,"missing":missing});
        let path = root.join("manifest.json");
        fs::write(&path, serde_json::to_vec_pretty(&manifest).unwrap()).map_err(|source| {
            DebuggerError::Report {
                path: path.clone(),
                source,
            }
        })?;
        eprintln!("artifacts: {}", path.display());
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
