use remu_isa::isa::IsaBase;
use remu_simulator::CpuOption;
use rtl_config::cli::{DesignOptions, DesignTarget};

use crate::RtlTarget;

pub(crate) struct CosimOptions {
    pub(crate) target: RtlTarget,
    pub(crate) args: Vec<String>,
    pub(crate) watchdog: Option<String>,
}

impl CosimOptions {
    pub(crate) fn parse(cpu: &CpuOption) -> Result<Self, String> {
        let options = cpu.backend_args()?;
        let target = options
            .get("target")
            .unwrap_or("core")
            .parse::<RtlTarget>()?;
        let mut overrides = options
            .iter()
            .filter(|(key, _)| !matches!(*key, "action" | "target" | "watchdog"));
        if options
            .get("default-pc")
            .or(options.get("defaultPc"))
            .is_some()
        {
            return Err("use node init-pc to set both the RTL and simulator reset PC".into());
        }
        let args = match &target {
            RtlTarget::Core => DesignOptions::arguments(DesignTarget::Core, overrides)?,
            RtlTarget::Tile => DesignOptions::arguments(DesignTarget::Tile, overrides)?,
            RtlTarget::Subject(_) => {
                if let Some((key, _)) = overrides.next() {
                    return Err(format!("{key} cannot be passed to an external subject"));
                }
                Vec::new()
            }
        };
        Ok(Self {
            target,
            args,
            watchdog: options.get("watchdog").map(str::to_owned),
        })
    }

    pub(crate) fn with_reset_pc(mut self, reset_pc: u64) -> Result<Self, String> {
        if let Some(subject) = self.target.subject() {
            if subject.entry != reset_pc {
                return Err(format!(
                    "{} requires entry {:#x}, got {reset_pc:#x}",
                    subject.name, subject.entry
                ));
            }
        } else {
            self.args.push(format!("--default-pc={reset_pc}"));
        }
        Ok(self)
    }
}

pub fn validate_options(cpu: &CpuOption, require_commits: bool) -> Result<(), String> {
    let options = CosimOptions::parse(cpu)?;
    if options.target.subject().is_some() {
        if cpu.isa.base == IsaBase::Rv32Imf {
            return Err("RV32IMF requires a core or tile with fp_trace".into());
        }
        if require_commits {
            return Err("--max-commits requires an instruction retirement stream".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(raw: &[&str]) -> Result<CosimOptions, String> {
        CosimOptions::parse(&CpuOption {
            sim_opt: raw.iter().map(|s| s.parse().unwrap()).collect(),
            ..Default::default()
        })
    }

    #[test]
    fn build_uses_resolved_reset_vector_and_only_design_options() {
        let spec = options(&[
            "watchdog=3x5",
            "keep-ports=true",
            "lsqDepth=8",
            "action=run",
        ])
        .unwrap();
        assert_eq!(spec.watchdog.as_deref(), Some("3x5"));
        let args = spec.with_reset_pc(0x8000_1000).unwrap().args;
        assert_eq!(
            args,
            [
                "--keep-ports=true",
                "--cq-depth=8",
                "--default-pc=2147487744"
            ]
        );
        let alias = options(&["cq-depth=8", "keep-ports=true"]).unwrap();
        assert_eq!(args, alias.with_reset_pc(0x8000_1000).unwrap().args);
    }

    #[test]
    fn rejects_invalid_options_before_building() {
        for arg in [
            "defaultPc=42",
            "default-pc=42",
            "flow=yosys",
            "isa=riscv64i",
            "outDir=elsewhere",
            "unknown=value",
            "icache=none",
        ] {
            assert!(options(&[arg]).is_err(), "{arg}");
        }
        assert!(options(&["lsqDepth=8", "cq-depth=4"]).is_err());
        assert!(options(&["target=tile", "icache=none"]).is_ok());
    }

    #[test]
    fn subjects_enforce_their_declared_entry() {
        assert!(options(&["target=ibex", "bpu=off"]).is_err());
        let subject = || options(&["target=ibex"]).unwrap();
        assert!(subject().with_reset_pc(0x8000_1000).is_err());
        assert!(
            subject()
                .with_reset_pc(0x8000_0000)
                .unwrap()
                .args
                .is_empty()
        );
    }
}
