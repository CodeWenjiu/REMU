use clap::builder::styling;
use remu_debugger::{BackendArgKv, CpuOption, RunOptions};
use remu_isa::isa::IsaSpec;
use remu_state::bus::{DeviceConfig, MemRegionSpec, SystemResources};
use remu_types::{DifftestRef, Platform};
use std::path::PathBuf;

#[derive(clap::Parser, Debug, Clone)]
#[command(
    author,
    version,
    about,
    styles = styling::Styles::styled()
    .header(styling::AnsiColor::Green.on_default().bold())
    .usage(styling::AnsiColor::Green.on_default().bold())
    .literal(styling::AnsiColor::Blue.on_default().bold())
    .placeholder(styling::AnsiColor::Cyan.on_default())
)]
pub(crate) struct DebuggerOption {
    /// One processor per occurrence: comma-separated `KEY=VALUE` overrides
    /// (e.g. `--node elf=app.elf,isa=riscv32im`). A bare `--node` starts a CPU
    /// with no image.
    #[arg(
        long = "node",
        value_name = "KEY=VALUE",
        num_args = 0..=1,
        default_missing_value = "",
        value_parser = parse_node_spec,
        required = true
    )]
    node: Vec<NodeSpec>,

    /// Batch mode: run --startup commands, then quit.
    /// No implicit `continue`; use `continue` or `step N` in --startup to execute the program.
    #[arg(long)]
    pub batch: bool,

    #[command(flatten)]
    pub run: RunOptions,

    /// Startup sequence: commands run at startup (tokens joined with spaces; e.g. --startup '{' state reg pc write 0x1000 '}').
    /// Separate commands with `and` or `or` (both sequential, no short-circuiting).
    /// Runs in the TUI unless --batch is specified.
    #[arg(long = "startup", value_name = "TOKEN", num_args = 1..)]
    pub startup: Vec<String>,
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

fn parse_node_spec(s: &str) -> Result<NodeSpec, String> {
    if s.trim().is_empty() {
        return Ok(NodeSpec::default());
    }

    let mut spec = NodeSpec::default();
    let mut elf_seen = false;
    for part in s.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let (key, value) = part
            .split_once('=')
            .ok_or_else(|| format!("invalid --node entry {part:?}: expected KEY=VALUE"))?;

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
    pub(crate) fn cpu_options(&self) -> Vec<CpuOption> {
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
    const B: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/main.rs");
    const CONF: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../configs/devices/mailbox.conf"
    );

    fn elf(path: &str) -> String {
        format!("elf={path}")
    }

    #[test]
    fn node_options_expand_one_per_spec() {
        let (a, b) = (elf(A), elf(B));
        let opt = DebuggerOption::try_parse_from(["remu_tui", "--node", &a, "--node", &b]).unwrap();

        let cpus = opt.cpu_options();
        assert_eq!(cpus.len(), 2);
        assert_eq!(cpus[0].state.bus.elf, Some(PathBuf::from(A)));
        assert_eq!(cpus[1].state.bus.elf, Some(PathBuf::from(B)));
    }

    #[test]
    fn bare_node_adds_a_processor_without_an_image() {
        let (a, b) = (elf(A), elf(B));
        let opt =
            DebuggerOption::try_parse_from(["remu_tui", "--node", &a, "--node", "--node", &b])
                .unwrap();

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
        assert!(DebuggerOption::try_parse_from(["remu_tui"]).is_err());
    }

    #[test]
    fn node_spec_rejects_a_bare_elf_path() {
        assert!(DebuggerOption::try_parse_from(["remu_tui", "--node", A]).is_err());
    }

    #[test]
    fn node_spec_overrides_cpu_and_bus_per_node() {
        let spec =
            format!("elf={B},isa=riscv32im,platform=nzea,difftest=spike,init-pc=0x8000_1000");
        let opt = DebuggerOption::try_parse_from(["remu_tui", "--node", &spec]).unwrap();

        let cpu = &opt.cpu_options()[0];
        assert_eq!(cpu.isa, "riscv32im".parse().unwrap());
        assert_eq!(cpu.platform, Platform::Nzea);
        assert_eq!(cpu.difftest, Some(DifftestRef::Spike));
        assert_eq!(cpu.state.reg.init_pc, 0x8000_1000);
        assert_eq!(cpu.state.bus.elf, Some(PathBuf::from(B)));
    }

    #[test]
    fn node_spec_collects_repeated_bus_entries() {
        let spec = format!(
            "elf={A},dev-addon={CONF},dev=uart_simple@0x1000_3000,dev=mailbox@0x1000_2000,\
             mem=ram@0x8000_0000:0x8000_1000,sim-opt=watchdog=5"
        );
        let opt = DebuggerOption::try_parse_from(["remu_tui", "--node", &spec]).unwrap();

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
        assert!(DebuggerOption::try_parse_from(["remu_tui", "--elf", A]).is_err());
    }
}
