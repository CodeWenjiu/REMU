remu_macro::mod_prv!(config);

use std::sync::Arc;

use remu_debugger::{Console, CpuOption, Debugger, DebuggerError, RemuIsaKind};
use remu_isa::isa::{RV32I, RV32I_zve32x_zvl128b, RV32IM, RV32IM_zve32x_zvl128b, RV64I, RV64IM};
use remu_simulator_nzea::{NzeaAction, NzeaIsaKind};
use remu_types::{DifftestRef, Platform, TracerDyn};

use self::config::{NzeaFast, NzeaMmioRemu, RemuFast, RemuMmioRemu, RemuMmioSpike};
use crate::flow::option::DebuggerOption;
use crate::interrupt::Interrupt;

pub(crate) fn boot(option: DebuggerOption, interrupt: Arc<Interrupt>) -> anyhow::Result<()> {
    let cpus = option.cpu_options();
    let nzea_nodes = cpus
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

    option.run.validate(&cpus).map_err(anyhow::Error::msg)?;
    if let [cpu] = cpus.as_slice()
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

    if option.batch {
        crate::batch::run(cpus, &option.startup, &interrupt, &option.run)
    } else {
        crate::tui::run(cpus, &option.startup, &interrupt)
    }
}

pub(crate) fn spawn(
    cpu: CpuOption,
    tracer: impl FnOnce() -> TracerDyn + Send + 'static,
    console: Arc<dyn Console>,
    interrupt: &Interrupt,
) -> Result<Debugger, DebuggerError> {
    macro_rules! start {
        ($config:ident, $isa:ty) => {
            Debugger::new::<$config<$isa>>(cpu, tracer, console, interrupt.arm())
        };
    }
    macro_rules! spawn_remu {
        ($config:ident) => {
            match RemuIsaKind::from_isa_spec_or_panic(&cpu.isa) {
                RemuIsaKind::Rv32I => start!($config, RV32I),
                RemuIsaKind::Rv32Im => start!($config, RV32IM),
                RemuIsaKind::Rv32IZve32xZvl128b => start!($config, RV32I_zve32x_zvl128b),
                RemuIsaKind::Rv32ImZve32xZvl128b => start!($config, RV32IM_zve32x_zvl128b),
                RemuIsaKind::Rv64I => start!($config, RV64I),
                RemuIsaKind::Rv64Im => start!($config, RV64IM),
            }
        };
    }
    macro_rules! spawn_nzea {
        ($config:ident) => {
            match NzeaIsaKind::from_isa_spec_or_panic(&cpu.isa) {
                NzeaIsaKind::Rv32I => start!($config, RV32I),
                NzeaIsaKind::Rv32Im => start!($config, RV32IM),
                NzeaIsaKind::Rv64I => start!($config, RV64I),
                NzeaIsaKind::Rv64Im => start!($config, RV64IM),
            }
        };
    }
    match (cpu.platform, cpu.difftest) {
        (Platform::Nzea, None) => spawn_nzea!(NzeaFast),
        (Platform::Nzea, Some(DifftestRef::Remu)) => spawn_nzea!(NzeaMmioRemu),
        (Platform::Nzea, Some(DifftestRef::Spike)) => {
            panic!("nzea + difftest spike not supported yet")
        }
        (_, None) => spawn_remu!(RemuFast),
        (_, Some(DifftestRef::Remu)) => spawn_remu!(RemuMmioRemu),
        (_, Some(DifftestRef::Spike)) => spawn_remu!(RemuMmioSpike),
    }
}
