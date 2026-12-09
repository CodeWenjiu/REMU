//! Debugger entry: wires [`DebuggerOption`] to the correct simulator + ISA generic.

remu_macro::mod_prv!(config);

use std::sync::Arc;

use remu_debugger::{DebuggerOption, DebuggerRunner, Interrupt};
use remu_harness::{CpuOption, NodeSpawner, RemuIsaKind};
use remu_isa::isa::{RV32I, RV32I_zve32x_zvl128b, RV32IM, RV32IM_zve32x_zvl128b, RV64I, RV64IM};
use remu_simulator_nzea::{NzeaAction, NzeaIsaKind};
use remu_types::{DifftestRef, Platform};

use self::config::{NzeaFast, NzeaMmioRemu, RemuFast, RemuMmioRemu, RemuMmioSpike};

macro_rules! spawn_remu {
    ($kind:expr, $Config:ident, $id:expr, $opt:expr, $tracer:expr, $stop:expr) => {
        match $kind {
            RemuIsaKind::Rv32I => {
                remu_harness::spawn_node::<$Config<RV32I>>($id, $opt, $tracer, $stop)
            }
            RemuIsaKind::Rv32Im => {
                remu_harness::spawn_node::<$Config<RV32IM>>($id, $opt, $tracer, $stop)
            }
            RemuIsaKind::Rv32IZve32xZvl128b => {
                remu_harness::spawn_node::<$Config<RV32I_zve32x_zvl128b>>($id, $opt, $tracer, $stop)
            }
            RemuIsaKind::Rv32ImZve32xZvl128b => {
                remu_harness::spawn_node::<$Config<RV32IM_zve32x_zvl128b>>(
                    $id, $opt, $tracer, $stop,
                )
            }
            RemuIsaKind::Rv64I => {
                remu_harness::spawn_node::<$Config<RV64I>>($id, $opt, $tracer, $stop)
            }
            RemuIsaKind::Rv64Im => {
                remu_harness::spawn_node::<$Config<RV64IM>>($id, $opt, $tracer, $stop)
            }
        }
    };
}

macro_rules! spawn_nzea {
    ($kind:expr, $Config:ident, $id:expr, $opt:expr, $tracer:expr, $stop:expr) => {
        match $kind {
            NzeaIsaKind::Rv32I => {
                remu_harness::spawn_node::<$Config<RV32I>>($id, $opt, $tracer, $stop)
            }
            NzeaIsaKind::Rv32Im => {
                remu_harness::spawn_node::<$Config<RV32IM>>($id, $opt, $tracer, $stop)
            }
            NzeaIsaKind::Rv64I => {
                remu_harness::spawn_node::<$Config<RV64I>>($id, $opt, $tracer, $stop)
            }
            NzeaIsaKind::Rv64Im => {
                remu_harness::spawn_node::<$Config<RV64IM>>($id, $opt, $tracer, $stop)
            }
        }
    };
}

pub(crate) fn boot<R: DebuggerRunner>(
    option: DebuggerOption,
    runner: R,
    interrupt: Arc<Interrupt>,
) -> anyhow::Result<()> {
    let sim = option.simulator_option();
    let nzea_nodes = sim
        .cpus
        .iter()
        .filter(|cpu| cpu.platform == Platform::Nzea)
        .count();
    // The DPI channel holds one live instance: a single nzea node may coexist
    // with remu/spike nodes, but two nzea nodes would overwrite each other.
    if nzea_nodes > 1 {
        anyhow::bail!(
            "multiple nzea processors are not supported yet: the DPI channel is process-global"
        );
    }

    // Deploy to the board before anything of the run harness exists: hand the
    // program to `probe` and stop. No simulator is built (nor an ISA resolved),
    // so `action=flash` never touches the run path.
    if let [cpu] = sim.cpus.as_slice()
        && cpu.platform == Platform::Nzea
    {
        let backend = cpu.backend_args().map_err(|e| anyhow::anyhow!(e))?;
        let action = match backend.get("action") {
            None => NzeaAction::Run,
            Some(value) => value
                .parse::<NzeaAction>()
                .map_err(|e| anyhow::anyhow!(e))?,
        };
        if action == NzeaAction::Flash {
            let elf = cpu.state.bus.elf.as_deref().ok_or_else(|| {
                anyhow::anyhow!("--sim-opt action=flash needs exactly one --node ELF")
            })?;
            remu_simulator_nzea::flash(elf).map_err(|e| anyhow::anyhow!(e))?;
            return Ok(());
        }
    }

    runner.run(option, interrupt, node_spawner())
}

/// Pick the concrete `PlatformConfig` per node from its own `CpuOption`.
fn node_spawner() -> Arc<NodeSpawner> {
    Arc::new(|id, cpu: CpuOption, make_tracer, stop| {
        let isa = cpu.isa;
        let platform = cpu.platform;
        let difftest = cpu.difftest;
        match platform {
            Platform::Nzea => {
                let kind = NzeaIsaKind::from_isa_spec_or_panic(&isa);
                match difftest {
                    None => spawn_nzea!(kind, NzeaFast, id, cpu, make_tracer, stop),
                    Some(DifftestRef::Remu) => {
                        spawn_nzea!(kind, NzeaMmioRemu, id, cpu, make_tracer, stop)
                    }
                    Some(DifftestRef::Spike) => panic!("nzea + difftest spike not supported yet"),
                }
            }
            _ => {
                let kind = RemuIsaKind::from_isa_spec_or_panic(&isa);
                match difftest {
                    None => spawn_remu!(kind, RemuFast, id, cpu, make_tracer, stop),
                    Some(DifftestRef::Remu) => {
                        spawn_remu!(kind, RemuMmioRemu, id, cpu, make_tracer, stop)
                    }
                    Some(DifftestRef::Spike) => {
                        spawn_remu!(kind, RemuMmioSpike, id, cpu, make_tracer, stop)
                    }
                }
            }
        }
    })
}
