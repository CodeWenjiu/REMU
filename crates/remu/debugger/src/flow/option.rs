use std::borrow::Cow;
use std::path::PathBuf;
use std::time::Duration;

use remu_harness::{BackendArgKv, CpuOption, MonitorOptions};
use remu_isa::isa::IsaSpec;
use remu_simulator_cosim::validate_options as validate_cosim_options;
use remu_state::bus::{DeviceConfig, MemRegionSpec, SystemResources};
use remu_types::{DifftestRef, Platform};

use crate::{Debugger, DebuggerError};

#[derive(clap::Parser, Debug, Clone)]
pub struct DebuggerOption {
    /// Each --node starts a processor, optionally with comma-separated KEY=VALUE fields.
    /// Commas within a list are allowed. Use a JSON string for a value containing
    /// another assignment, e.g. --node 'app-args="x=1,y=2",isa=riscv32im'.
    #[arg(
        long = "node",
        value_name = "KEY=VALUE",
        num_args = 0..=1,
        default_missing_value = "",
        value_parser = parse_node_spec,
        required = true
    )]
    node: Vec<NodeSpec>,

    #[command(flatten)]
    pub run: RunOptions,

    /// Startup sequence: commands run at startup (tokens joined with spaces; e.g. --startup '{' state reg pc write 0x1000 '}').
    /// Separate commands with `and` or `or` (both sequential, no short-circuiting).
    #[arg(long = "startup", value_name = "TOKEN", num_args = 1..)]
    pub startup: Vec<String>,
}

#[derive(clap::Args, Debug, Clone, Default, PartialEq)]
pub struct RunOptions {
    /// Stop each node after this many commits, across all startup commands.
    #[arg(long)]
    pub max_commits: Option<u64>,
    /// Stop at the first step boundary at or beyond this cycle (cosim only).
    #[arg(long)]
    pub max_cycles: Option<u64>,
    /// Limit each node's cumulative simulation time in milliseconds.
    #[arg(long)]
    pub max_wall_ms: Option<u64>,
    /// Emit per-node JSON progress to stderr during simulation.
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
    pub progress_ms: Option<u64>,
    /// Write JSON results. Any run option requires successful completion of every node.
    #[arg(long)]
    pub run_report: Option<PathBuf>,
    /// Save per-node diagnostics in a new directory, including successful runs.
    #[arg(long, value_name = "DIR")]
    pub artifacts: Option<PathBuf>,
    /// Number of recent retirements to retain (default 64).
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
    pub history: Option<u32>,
    /// Verify a single cosim execution from reset against a saved manifest.
    #[arg(long, value_name = "MANIFEST")]
    pub replay: Option<PathBuf>,
    /// Capture an inclusive range of cosim cycles, numbered from 1.
    #[arg(long, value_name="FIRST..LAST", value_parser=parse_window)]
    pub wave_window: Option<(u64, u64)>,
}

fn parse_window(raw: &str) -> Result<(u64, u64), String> {
    let (a, b) = raw.split_once("..").ok_or("expected FIRST..LAST")?;
    let first = a.parse::<u64>().map_err(|_| "invalid first cycle")?;
    let last = b.parse::<u64>().map_err(|_| "invalid last cycle")?;
    if first == 0 || last < first {
        return Err("expected 1 <= FIRST <= LAST".into());
    }
    Ok((first, last))
}

impl RunOptions {
    pub(crate) fn validate(&self, cpus: &[CpuOption]) -> Result<(), String> {
        for cpu in cpus {
            if cpu.platform == Platform::Cosim {
                validate_cosim_options(cpu, self.max_commits.is_some())?;
            } else if self.max_cycles.is_some() {
                return Err("--max-cycles requires cosim on every node".into());
            }
        }
        Ok(())
    }

    pub fn configure(&self, debuggers: &mut [Debugger]) -> Result<(), DebuggerError> {
        self.configure_batch(debuggers, false, Default::default())
    }

    pub(crate) fn configure_batch(
        &self,
        debuggers: &mut [Debugger],
        capture: bool,
        mut monitor: MonitorOptions,
    ) -> Result<(), DebuggerError> {
        if capture || self != &Self::default() {
            for (node, debugger) in debuggers.iter_mut().enumerate() {
                let extra = std::mem::take(&mut monitor);
                debugger.configure_run(MonitorOptions {
                    node,
                    max_commits: self.max_commits.into_iter().chain(extra.max_commits).min(),
                    max_cycles: self.max_cycles.into_iter().chain(extra.max_cycles).min(),
                    max_wall: self.max_wall_ms.map(Duration::from_millis),
                    progress: self.progress_ms.map(Duration::from_millis),
                    capture: capture || self.run_report.is_some() || self.history.is_some(),
                    history: self.history.map(|n| n as usize),
                    ..extra
                })?;
            }
        }
        Ok(())
    }
}

/// One simulated processor. Every field is optional: unset entries start from
/// [`CpuOption::default`], and only this CPU is changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct NodeSpec {
    pub elf: Option<PathBuf>,
    pub isa: Option<IsaSpec>,
    pub platform: Option<Platform>,
    /// `Some(None)` clears the default reference; `None` keeps it.
    pub difftest: Option<Option<DifftestRef>>,
    pub init_pc: Option<u32>,
    pub firmware: Option<PathBuf>,
    pub app: Option<PathBuf>,
    pub app_args: Option<String>,
    pub mem_base: Option<PathBuf>,
    pub dev_base: Option<PathBuf>,
    pub mem_addon: Vec<PathBuf>,
    pub dev_addon: Vec<PathBuf>,
    pub mem: Vec<MemRegionSpec>,
    pub devices: Vec<DeviceConfig>,
    pub sim_opt: Vec<BackendArgKv>,
}

impl NodeSpec {
    fn apply(&self, cpu: &mut CpuOption) {
        if let Some(isa) = self.isa {
            cpu.isa = isa;
        }
        if let Some(platform) = self.platform {
            cpu.platform = platform;
        }
        if let Some(difftest) = self.difftest {
            cpu.difftest = difftest;
        }
        if let Some(init_pc) = self.init_pc {
            cpu.state.reg.init_pc = init_pc;
        }
        if !self.sim_opt.is_empty() {
            cpu.sim_opt.extend(self.sim_opt.iter().cloned());
        }

        let bus = &mut cpu.state.bus;
        bus.elf = self.elf.clone();
        if let Some(path) = &self.firmware {
            bus.firmware = Some(path.clone());
        }
        if let Some(path) = &self.app {
            bus.app = Some(path.clone());
        }
        if let Some(args) = &self.app_args {
            bus.app_args = Some(args.clone());
        }
        if let Some(path) = &self.mem_base {
            bus.mem_base = Some(path.clone());
        }
        if let Some(path) = &self.dev_base {
            bus.dev_base = Some(path.clone());
        }
        if !self.mem_addon.is_empty() {
            bus.mem_addon.extend(self.mem_addon.iter().cloned());
        }
        if !self.dev_addon.is_empty() {
            bus.dev_addon.extend(self.dev_addon.iter().cloned());
        }
        if !self.mem.is_empty() {
            bus.mem.extend(self.mem.iter().cloned());
        }
        if !self.devices.is_empty() {
            bus.devices.extend(self.devices.iter().cloned());
        }
    }
}

fn node_value(raw: &str) -> Result<(Cow<'_, str>, &str), String> {
    if raw.starts_with('"') {
        let mut strings = serde_json::Deserializer::from_str(raw).into_iter::<String>();
        let value = strings
            .next()
            .ok_or("missing quoted --node value")?
            .map_err(|e| format!("invalid quoted --node value: {e}"))?;
        let rest = raw[strings.byte_offset()..].trim_start();
        if !rest.is_empty() && !rest.starts_with(',') {
            return Err("expected a comma after quoted --node value".into());
        }
        return Ok((Cow::Owned(value), rest));
    }

    for (pos, _) in raw.match_indices(',') {
        let next = raw[pos + 1..].split(',').next().unwrap_or_default();
        if next.trim().is_empty() || next.contains('=') {
            return Ok((Cow::Borrowed(raw[..pos].trim_end()), &raw[pos..]));
        }
    }
    Ok((Cow::Borrowed(raw.trim_end()), ""))
}

fn parse_node_spec(mut s: &str) -> Result<NodeSpec, String> {
    let mut spec = NodeSpec::default();
    let mut elf_seen = false;
    loop {
        s = s.trim_start_matches(|c: char| c == ',' || c.is_whitespace());
        if s.is_empty() {
            break;
        }
        let (key, raw) = s
            .split_once('=')
            .filter(|(key, _)| !key.contains(','))
            .ok_or_else(|| format!("invalid --node entry {s:?}: expected KEY=VALUE"))?;
        let (value, rest) = node_value(raw)?;
        let value = value.as_ref();
        s = rest;

        match key {
            "elf" => {
                if elf_seen {
                    return Err("--node: elf specified twice".to_string());
                }
                spec.elf = if value.is_empty() {
                    None
                } else {
                    Some(existing_file(value)?)
                };
                elf_seen = true;
            }
            "isa" => spec.isa = Some(value.parse()?),
            "platform" => spec.platform = Some(value.parse()?),
            "difftest" => spec.difftest = Some(parse_difftest(value)?),
            "init-pc" => {
                spec.init_pc =
                    Some(remu_fmt::parse_prefixed_uint::<u32>(value).map_err(|e| e.to_string())?)
            }
            "firmware" => spec.firmware = Some(existing_file(value)?),
            "app" => spec.app = Some(existing_file(value)?),
            "app-args" => spec.app_args = Some(value.to_string()),
            "mem-base" => spec.mem_base = Some(PathBuf::from(value)),
            "dev-base" => spec.dev_base = Some(PathBuf::from(value)),
            "mem-addon" => spec.mem_addon.push(PathBuf::from(value)),
            "dev-addon" => spec.dev_addon.push(PathBuf::from(value)),
            "mem" => spec.mem.push(value.parse()?),
            "dev" => spec.devices.push(value.parse()?),
            "sim-opt" => spec.sim_opt.push(value.parse()?),
            other => {
                return Err(format!(
                    "unknown --node key {other:?}; expected elf, isa, platform, difftest, init-pc, \
                     firmware, app, app-args, mem-base, dev-base, mem-addon, dev-addon, mem, dev, \
                     sim-opt"
                ));
            }
        }
    }
    Ok(spec)
}

fn parse_difftest(s: &str) -> Result<Option<DifftestRef>, String> {
    match s.trim().to_ascii_lowercase().as_str() {
        "none" | "off" => Ok(None),
        _ => Ok(Some(s.parse()?)),
    }
}

fn existing_file(s: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(s);
    if path.is_file() {
        Ok(path)
    } else {
        Err(format!("File Does Not Exist or It Is Not a File: '{s}'"))
    }
}

impl DebuggerOption {
    /// One per `--node`, each starting from [`CpuOption::default`] and
    /// applying that node's overrides.
    pub fn cpu_options(&self) -> Vec<CpuOption> {
        let system_resources = SystemResources::default();
        self.node
            .iter()
            .map(|node| {
                let mut cpu = CpuOption::default();
                node.apply(&mut cpu);
                cpu.state.bus.system_resources = system_resources.clone();
                cpu
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    const A: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    const B: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/lib.rs");
    const CONF: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../configs/devices/mailbox.conf"
    );

    fn elf(path: &str) -> String {
        format!("elf={path}")
    }

    #[test]
    fn run_options_parse_without_a_frontend() {
        let opt = DebuggerOption::try_parse_from([
            "remu",
            "--node",
            "--max-commits",
            "42",
            "--startup",
            "continue",
        ])
        .unwrap();
        assert_eq!(opt.run.max_commits, Some(42));
        assert_eq!(opt.startup, ["continue"]);
    }

    #[test]
    fn node_options_expand_one_per_spec() {
        let (a, b) = (elf(A), elf(B));
        let opt = DebuggerOption::try_parse_from(["remu", "--node", &a, "--node", &b]).unwrap();

        let cpus = opt.cpu_options();
        assert_eq!(cpus.len(), 2);
        assert_eq!(cpus[0].state.bus.elf, Some(PathBuf::from(A)));
        assert_eq!(cpus[1].state.bus.elf, Some(PathBuf::from(B)));
    }

    #[test]
    fn bare_node_adds_a_processor_without_an_image() {
        let (a, b) = (elf(A), elf(B));
        let opt =
            DebuggerOption::try_parse_from(["remu", "--node", &a, "--node", "--node", &b]).unwrap();

        assert_eq!(
            opt.node,
            vec![
                NodeSpec {
                    elf: Some(PathBuf::from(A)),
                    ..Default::default()
                },
                NodeSpec::default(),
                NodeSpec {
                    elf: Some(PathBuf::from(B)),
                    ..Default::default()
                },
            ]
        );
        let cpus = opt.cpu_options();
        assert_eq!(cpus.len(), 3);
        assert_eq!(cpus[1].state.bus.elf, None);
    }

    #[test]
    fn no_node_flag_is_an_error() {
        assert!(DebuggerOption::try_parse_from(["remu"]).is_err());
    }

    #[test]
    fn node_spec_rejects_a_bare_elf_path() {
        assert!(DebuggerOption::try_parse_from(["remu", "--node", A]).is_err());
    }

    #[test]
    fn node_spec_rejects_the_old_backend_name() {
        let error =
            DebuggerOption::try_parse_from(["remu", "--node", "platform=nzea"]).unwrap_err();
        assert!(error.to_string().contains("cosim"));
    }

    #[test]
    fn node_spec_overrides_cpu_and_bus_per_node() {
        let spec =
            format!("elf={B},isa=riscv32im,platform=cosim,difftest=spike,init-pc=0x8000_1000");
        let opt = DebuggerOption::try_parse_from(["remu", "--node", &spec]).unwrap();

        let cpu = &opt.cpu_options()[0];
        assert_eq!(cpu.isa, "riscv32im".parse().unwrap());
        assert_eq!(cpu.platform, Platform::Cosim);
        assert_eq!(cpu.difftest, Some(DifftestRef::Spike));
        assert_eq!(cpu.state.reg.init_pc, 0x8000_1000);
        assert_eq!(cpu.state.bus.elf, Some(PathBuf::from(B)));
    }

    #[test]
    fn node_lists_stop_at_the_next_assignment() {
        let bpu = "tage:64:8:3:2:8/4/5,8/8/6";
        for option in [format!("bpu={bpu}"), format!("\"bpu={bpu}\"")] {
            let node = format!(
                "platform=cosim,sim-opt={option},sim-opt=watchdog=3x5, isa=riscv32im,difftest=remu"
            );
            let parsed = DebuggerOption::try_parse_from(["remu", "--node", &node]).unwrap();
            let cpus = parsed.prepare().unwrap().unwrap();
            let args = cpus[0].backend_args().unwrap();
            assert_eq!(args.get("bpu"), Some(bpu));
            assert_eq!(args.get("watchdog"), Some("3x5"));
            assert_eq!(cpus[0].isa, "riscv32im".parse().unwrap());
            assert_eq!(cpus[0].difftest, Some(DifftestRef::Remu));
        }
    }

    #[test]
    fn quoted_node_values_preserve_embedded_assignments_and_escapes() {
        let spec = parse_node_spec(
            r#"app-args="x=1,platform=spike,\"路径\"\\data ",dev-addon="a,b=c",platform=cosim"#,
        )
        .unwrap();
        assert_eq!(
            spec.app_args.as_deref(),
            Some("x=1,platform=spike,\"路径\"\\data ")
        );
        assert_eq!(spec.dev_addon, [PathBuf::from("a,b=c")]);
        assert_eq!(spec.platform, Some(Platform::Cosim));
        let spec = parse_node_spec(r#"app-args=a,b,c,dev-base=C:\path\file,,"#).unwrap();
        assert_eq!(spec.app_args.as_deref(), Some("a,b,c"));
        assert_eq!(spec.dev_base, Some(PathBuf::from(r"C:\path\file")));
    }

    #[test]
    fn arbitrary_list_values_do_not_hide_duplicate_or_invalid_fields() {
        for raw in [
            r#"app-args="x,y"#,
            r#"app-args="x,y"isa=riscv32im"#,
            r#"app-args="x,y",unknown=value"#,
            "app-args=x,y,unknown=value",
            "elf=,app-args=x,y,elf=",
            "bare,app-args=x,y",
        ] {
            assert!(parse_node_spec(raw).is_err(), "{raw}");
        }
        let node = r#"platform=cosim,sim-opt="bpu=off,more",sim-opt=bpu=off"#;
        let parsed = DebuggerOption::try_parse_from(["remu", "--node", node]).unwrap();
        assert!(parsed.prepare().unwrap_err().contains("duplicate"));
    }

    #[test]
    fn node_spec_collects_repeated_bus_entries() {
        let spec = format!(
            "elf={A},dev-addon={CONF},dev=uart_simple@0x1000_3000,dev=mailbox@0x1000_2000,\
             mem=ram@0x8000_0000:0x8000_1000,sim-opt=watchdog=5"
        );
        let opt = DebuggerOption::try_parse_from(["remu", "--node", &spec]).unwrap();

        let cpu = &opt.cpu_options()[0];
        let bus = &cpu.state.bus;
        assert_eq!(bus.dev_addon, vec![PathBuf::from(CONF)]);
        assert_eq!(
            bus.devices,
            vec![
                DeviceConfig {
                    kind: remu_state::bus::DeviceKind::UartSimple,
                    start: 0x1000_3000,
                },
                DeviceConfig {
                    kind: remu_state::bus::DeviceKind::Mailbox,
                    start: 0x1000_2000,
                },
            ]
        );
        assert_eq!(bus.mem.len(), 1);
        assert_eq!(cpu.sim_opt.len(), 1);
    }

    #[test]
    fn elf_flag_is_gone() {
        assert!(DebuggerOption::try_parse_from(["remu", "--elf", A]).is_err());
    }
}
