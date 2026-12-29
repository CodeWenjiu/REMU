use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use remu_isa::isa::{
    RV32I, RV32I_zve32x_zvl128b, RV32IM, RV32IM_zve32x_zvl128b, RV32IMF, RV64I, RV64IM,
};
use remu_simulator_cosim::{CosimAction, CosimIsaKind};
use remu_types::{DifftestRef, Platform, TracerDyn};

use crate::flow::generic::{CosimFast, CosimMmioRemu, RemuFast, RemuMmioRemu, RemuMmioSpike};
use crate::{Console, CpuOption, Debugger, DebuggerError, DebuggerOption, RemuIsaKind};

impl DebuggerOption {
    /// Returns the CPUs to start, or None after a successful flash operation.
    pub fn prepare(&self) -> Result<Option<Vec<CpuOption>>, String> {
        let cpus = self.cpu_options();
        if cpus
            .iter()
            .filter(|cpu| cpu.platform == Platform::Cosim)
            .count()
            > 1
        {
            return Err(
                "multiple cosim processors are not supported yet: the DPI channel is process-global"
                    .into(),
            );
        }
        for cpu in &cpus {
            if cpu.isa.base == remu_isa::isa::IsaBase::Rv32Imf
                && (!matches!(cpu.platform, Platform::Remu | Platform::Cosim)
                    || cpu.difftest == Some(DifftestRef::Spike)
                    || cpu.isa.extensions != remu_isa::isa::ExtensionSpec::None)
            {
                return Err("RV32IMF supports difftest=remu and no vector extensions".into());
            }
            if cpu.platform == Platform::Cosim {
                if cpu.difftest == Some(DifftestRef::Spike) {
                    return Err("cosim supports difftest=remu only".into());
                }
                if CosimIsaKind::try_from_isa_spec(&cpu.isa).is_none() {
                    return Err(format!("unsupported cosim ISA: {:?}", cpu.isa));
                }
            }
        }
        self.run.validate(&cpus)?;
        if let [cpu] = cpus.as_slice()
            && cpu.platform == Platform::Cosim
            && cpu
                .backend_args()?
                .get("action")
                .unwrap_or("run")
                .parse::<CosimAction>()?
                == CosimAction::Flash
        {
            let elf = cpu
                .state
                .bus
                .elf
                .as_deref()
                .ok_or("--sim-opt action=flash needs exactly one --node ELF")?;
            remu_simulator_cosim::flash(elf)?;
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
        macro_rules! spawn_cosim {
            ($config:ident) => {
                match CosimIsaKind::from_isa_spec_or_panic(&cpu.isa) {
                    CosimIsaKind::Rv32I => start!($config, RV32I),
                    CosimIsaKind::Rv32Im => start!($config, RV32IM),
                    CosimIsaKind::Rv32Imf => start!($config, RV32IMF),
                    CosimIsaKind::Rv64I => start!($config, RV64I),
                    CosimIsaKind::Rv64Im => start!($config, RV64IM),
                }
            };
        }
        match (cpu.platform, cpu.difftest) {
            (Platform::Cosim, None) => spawn_cosim!(CosimFast),
            (Platform::Cosim, Some(DifftestRef::Remu)) => spawn_cosim!(CosimMmioRemu),
            (Platform::Cosim, Some(DifftestRef::Spike)) => Err(DebuggerError::CommandParse(
                "cosim supports difftest=remu only".into(),
            )),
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
                vec!["--node", "platform=cosim", "--node", "platform=cosim"],
                "DPI channel",
            ),
            (vec!["--node", "platform=cosim,sim-opt=action=flash"], "ELF"),
            (vec!["--node", "isa=riscv32imf,difftest=spike"], "RV32IMF"),
            (
                vec!["--node", "platform=cosim,difftest=spike"],
                "difftest=remu",
            ),
            (vec!["--node", "--max-cycles", "10"], "requires cosim"),
        ] {
            let options =
                DebuggerOption::try_parse_from(std::iter::once("remu").chain(args)).unwrap();
            assert!(options.prepare().unwrap_err().contains(expected));
        }
    }
}
