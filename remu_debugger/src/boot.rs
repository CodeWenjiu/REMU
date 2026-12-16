use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use remu_isa::isa::{
    RV32I, RV32I_zve32x_zvl128b, RV32IM, RV32IM_zve32x_zvl128b, RV32IMF, RV64I, RV64IM,
};
use remu_simulator_nzea::{NzeaAction, NzeaIsaKind};
use remu_types::{DifftestRef, Platform, TracerDyn};

use crate::flow::generic::{NzeaFast, NzeaMmioRemu, RemuFast, RemuMmioRemu, RemuMmioSpike};
use crate::{Console, CpuOption, Debugger, DebuggerError, DebuggerOption, RemuIsaKind};

impl DebuggerOption {
    /// Returns the CPUs to start, or None after a successful flash operation.
    pub fn prepare(&self) -> Result<Option<Vec<CpuOption>>, String> {
        let cpus = self.cpu_options();
        if cpus
            .iter()
            .filter(|cpu| cpu.platform == Platform::Nzea)
            .count()
            > 1
        {
            return Err(
                "multiple nzea processors are not supported yet: the DPI channel is process-global"
                    .into(),
            );
        }
        for cpu in &cpus {
            if cpu.isa.base == remu_isa::isa::IsaBase::Rv32Imf
                && (!matches!(cpu.platform, Platform::Remu | Platform::Nzea)
                    || cpu.difftest == Some(DifftestRef::Spike)
                    || cpu.isa.extensions != remu_isa::isa::ExtensionSpec::None)
            {
                return Err("RV32IMF supports difftest=remu and no vector extensions".into());
            }
        }
        self.run.validate(&cpus)?;
        if let [cpu] = cpus.as_slice()
            && cpu.platform == Platform::Nzea
            && cpu
                .backend_args()?
                .get("action")
                .unwrap_or("run")
                .parse::<NzeaAction>()?
                == NzeaAction::Flash
        {
            let elf = cpu
                .state
                .bus
                .elf
                .as_deref()
                .ok_or("--sim-opt action=flash needs exactly one --node ELF")?;
            remu_simulator_nzea::flash(elf)?;
            return Ok(None);
        }
        Ok(Some(cpus))
    }
}

impl Debugger {
    pub fn spawn(
        cpu: CpuOption,
        tracer: impl FnOnce() -> TracerDyn + Send + 'static,
        console: Arc<dyn Console>,
        stop: Arc<AtomicBool>,
    ) -> Result<Debugger, DebuggerError> {
        macro_rules! start {
            ($config:ident, $isa:ty) => {
                Debugger::new::<$config<$isa>>(cpu, tracer, console, stop)
            };
        }
        macro_rules! spawn_remu {
            ($config:ident) => {
                match RemuIsaKind::from_isa_spec_or_panic(&cpu.isa) {
                    RemuIsaKind::Rv32I => start!($config, RV32I),
                    RemuIsaKind::Rv32Im => start!($config, RV32IM),
                    RemuIsaKind::Rv32Imf => start!($config, RV32IMF),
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
                    NzeaIsaKind::Rv32Imf => start!($config, RV32IMF),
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
}

#[cfg(test)]
mod tests {
    use super::DebuggerOption;
    use clap::Parser;

    #[test]
    fn prepare_checks_node_constraints_before_spawn() {
        for (args, expected) in [
            (
                vec!["--node", "platform=nzea", "--node", "platform=nzea"],
                "DPI channel",
            ),
            (vec!["--node", "platform=nzea,sim-opt=action=flash"], "ELF"),
            (vec!["--node", "isa=riscv32imf,difftest=spike"], "RV32IMF"),
            (vec!["--node", "--max-cycles", "10"], "requires nzea"),
        ] {
            let options =
                DebuggerOption::try_parse_from(std::iter::once("remu").chain(args)).unwrap();
            assert!(options.prepare().unwrap_err().contains(expected));
        }
    }
}
