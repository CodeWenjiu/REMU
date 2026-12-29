remu_macro::mod_prv!(bpu, report);

use crate::{Isa, invalid, require_unset, target::DesignTarget};
use bpu::parse_bpu;
use clap::builder::{PossibleValuesParser, TypedValueParser};
use remu_macro::require;
use rtl_core::{
    BypassLevel, CorePolicy, Implementation, InstructionBuffer, MemoryConfig, PcStep,
    back::int::{AluStyle, DivStyle, MulStyle},
};
use std::io;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Profile {
    Baseline,
    Area,
    Ppa,
    Freq,
    Ipc,
}

impl Profile {
    fn parse(token: &str) -> io::Result<Self> {
        match token.trim().to_ascii_lowercase().as_str() {
            "baseline" => Ok(Self::Baseline),
            "area" => Ok(Self::Area),
            "ppa" => Ok(Self::Ppa),
            "freq" => Ok(Self::Freq),
            "ipc" => Ok(Self::Ipc),
            _ => Err(invalid(format!(
                "unknown profile '{token}'; known: baseline, area, ppa, freq, ipc"
            ))),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Baseline => "baseline",
            Self::Area => "area",
            Self::Ppa => "ppa",
            Self::Freq => "freq",
            Self::Ipc => "ipc",
        }
    }
}

const PC_STEPS: [(&str, PcStep); 2] = [("native", PcStep::Native), ("prefix", PcStep::Prefix)];
const ALU_STYLES: [(&str, AluStyle); 3] = [
    ("compact", AluStyle::Compact),
    ("carry", AluStyle::Carry),
    ("fast", AluStyle::Fast),
];
const MUL_STYLES: [(&str, MulStyle); 4] = [
    ("balanced", MulStyle::Balanced),
    ("deep-pipe", MulStyle::DeepPipe),
    ("dsp", MulStyle::Dsp),
    ("iterative", MulStyle::Iterative),
];
const DIV_STYLES: [(&str, DivStyle); 3] = [
    ("restoring1b", DivStyle::Restoring1b),
    ("early-out", DivStyle::EarlyOut),
    ("radix4", DivStyle::Radix4),
];

fn styles<T: Copy + Send + Sync + 'static, const N: usize>(
    options: [(&'static str, T); N],
) -> impl TypedValueParser<Value = T> {
    PossibleValuesParser::new(options.map(|(name, _)| name))
        .map(move |name| options.iter().find(|(key, _)| *key == name).unwrap().1)
}

#[derive(clap::Args)]
pub(super) struct IntegerArgs {
    #[arg(long, value_parser = styles(PC_STEPS))]
    pc_step: Option<PcStep>,
    #[arg(long, value_parser = styles(ALU_STYLES))]
    pub(super) alu: Option<AluStyle>,
    #[arg(long, value_parser = styles(MUL_STYLES))]
    mul: Option<MulStyle>,
    #[arg(long, value_parser = styles(DIV_STYLES))]
    div: Option<DivStyle>,
}

impl IntegerArgs {
    pub(super) fn validate(&self, has_alu: bool, path: Option<Isa>) -> io::Result<()> {
        require!(
            path.is_some() || self.pc_step.is_none(),
            invalid("--pc-step requires an integer path")
        );
        require!(
            has_alu || self.alu.is_none(),
            invalid("--alu requires a target containing an ALU")
        );
        require!(
            path.is_some_and(|isa| isa.has_m) || (self.mul.is_none() && self.div.is_none()),
            invalid("--mul and --div require an M-enabled integer path")
        );
        Ok(())
    }

    pub(super) fn apply(&self, policy: &mut Implementation) {
        policy.pc_step = self.pc_step.unwrap_or(policy.pc_step);
        policy.alu = self.alu.unwrap_or(policy.alu);
        policy.mul = self.mul.unwrap_or(policy.mul);
        policy.div = self.div.unwrap_or(policy.div);
    }
}

#[derive(clap::Args)]
pub(super) struct PolicyArgs {
    #[arg(long, value_name = "baseline|area|ppa|freq|ipc", value_parser = Profile::parse)]
    profile: Option<Profile>,
    #[command(flatten)]
    integer: IntegerArgs,
    #[arg(long, value_parser = ["execute", "commit", "none"])]
    bypass: Option<String>,
    #[arg(
        long,
        visible_alias = "lsq-depth",
        alias = "lsqDepth",
        value_name = "0|2|4|8"
    )]
    cq_depth: Option<u32>,
    #[arg(long, value_name = "none|isolate")]
    power: Option<String>,
    #[arg(
        long = "csrPath",
        alias = "csr-path",
        value_name = "per-entry|sideband"
    )]
    csr_path: Option<String>,
    #[arg(long, value_name = "sb<0|2|4>:<lsu|cq>")]
    mem: Option<String>,
    #[arg(long, value_name = "serial|pipelined")]
    fpu: Option<String>,
    #[arg(long, value_name = "coupled|ibuf<N>|flow<N>")]
    front: Option<String>,
    #[arg(long, value_name = "single")]
    issue: Option<String>,
    #[arg(long, value_name = "off|bimodal|gshare|tage[+option:value]*")]
    bpu: Option<String>,
}

impl PolicyArgs {
    pub(super) fn profile_name(&self) -> &str {
        self.profile.unwrap_or(Profile::Baseline).name()
    }

    pub(super) fn integer_only(&self) -> io::Result<&IntegerArgs> {
        require_unset(
            &[
                (
                    "--profile",
                    self.profile.is_some_and(|p| p != Profile::Baseline),
                ),
                ("--front", self.front.is_some()),
                ("--bypass", self.bypass.is_some()),
                ("--cq-depth", self.cq_depth.is_some()),
                ("--bpu", self.bpu.is_some()),
                ("--power", self.power.is_some()),
                ("--csrPath", self.csr_path.is_some()),
                ("--mem", self.mem.is_some()),
                ("--fpu", self.fpu.is_some()),
                ("--issue", self.issue.is_some()),
            ],
            "a processor target",
        )?;
        Ok(&self.integer)
    }

    pub(super) fn resolve(&self, target: DesignTarget, isa: Isa) -> io::Result<Resolution> {
        self.integer.validate(true, Some(isa))?;
        let mut policy = profile_preset(self.profile.unwrap_or(Profile::Baseline), isa)?;
        self.integer.apply(&mut policy.implementation);
        if let Some(bypass) = self.bypass.as_deref() {
            policy.backend.bypass = match bypass {
                "none" => BypassLevel::None,
                "commit" => BypassLevel::Commit,
                "execute" => BypassLevel::Execute,
                _ => return Err(invalid("unknown bypass level")),
            };
        }
        if let Some(depth) = self.cq_depth {
            policy.backend.cq_depth = depth;
        }
        if let Some(front) = &self.front {
            policy.frontend.buffer = parse_front(front)?;
        }
        if let Some(value) = self.bpu.as_deref().map(str::trim) {
            policy.frontend.bpu = if value.eq_ignore_ascii_case("off") {
                None
            } else {
                Some(parse_bpu(value, isa)?)
            };
        }
        if let Some(power) = self.power.as_deref() {
            policy.implementation.operand_isolation = parse_power(power)?;
        }
        if let Some(csr) = self.csr_path.as_deref() {
            policy.backend.per_entry_csr = parse_csr_path(csr)?;
        }
        if let Some(mem) = self.mem.as_deref() {
            policy.memory = parse_mem(mem)?;
        }
        if let Some(fpu) = self.fpu.as_deref() {
            policy.implementation.pipelined_fpu = parse_fpu(fpu)?;
        }
        if let Some(issue) = self.issue.as_deref() {
            parse_issue(issue)?;
        }
        let requested = policy;
        if isa.has_c && self.bpu.is_none() {
            policy.frontend.bpu = None;
        }
        if target == DesignTarget::Fpga {
            policy = policy.for_fpga();
            if let Some(step) = self.integer.pc_step {
                policy.implementation.pc_step = step;
            }
        }
        policy.validate(isa).map_err(invalid)?;
        Ok(Resolution {
            requested,
            effective: policy,
        })
    }
}

pub(super) struct Resolution {
    requested: CorePolicy,
    pub(super) effective: CorePolicy,
}

fn profile_preset(profile: Profile, isa: Isa) -> io::Result<CorePolicy> {
    let mut policy = CorePolicy::BASELINE;
    let imp = &mut policy.implementation;
    match profile {
        Profile::Baseline => {}
        Profile::Area => {
            policy.backend.bypass = BypassLevel::Commit;
            policy.backend.cq_depth = 0;
            policy.frontend.bpu = None;
            imp.mul = MulStyle::Iterative;
        }
        Profile::Ppa => {
            policy.frontend.bpu = Some(parse_bpu(
                "bimodal:64:8+ras:2+returns:4+predecode:pair+btb:regs+targets:conditional",
                isa,
            )?);
            imp.div = DivStyle::EarlyOut;
            policy.memory.store_buffer_depth = 2;
            imp.pipelined_fpu = true;
        }
        Profile::Freq => {
            imp.alu = AluStyle::Fast;
            imp.mul = MulStyle::DeepPipe;
            imp.div = DivStyle::EarlyOut;
            imp.operand_isolation = false;
            policy.memory.store_buffer_depth = 2;
            imp.pipelined_fpu = true;
        }
        Profile::Ipc => {
            policy.frontend.bpu = Some(parse_bpu(
                "tage:64:32:3:2:16/4/6,16/8/7,16/16/8,16/32/9+ras:2+returns:4+predecode:both+index:xor+targets:conditional+train:pipe+history:spec+ways:4+lookup:staged+fill:pipe+restart:early+read:ahead",
                isa,
            )?);
            policy.backend.cq_depth = 8;
            imp.alu = AluStyle::Fast;
            imp.div = DivStyle::Radix4;
            policy.memory.store_buffer_depth = 4;
            policy.frontend.buffer = InstructionBuffer::Registered(8);
            imp.pipelined_fpu = true;
        }
    }
    Ok(policy)
}

fn parse_front(token: &str) -> io::Result<InstructionBuffer> {
    let norm = token.trim().to_ascii_lowercase();
    let depth = |digits: &str| {
        digits
            .parse::<u32>()
            .map_err(|_| invalid(format!("bad ibuf depth '{token}'")))
    };
    if norm == "coupled" || norm == "ibuf0" {
        Ok(InstructionBuffer::Coupled)
    } else if let Some(digits) = norm.strip_prefix("ibuf") {
        Ok(InstructionBuffer::Registered(depth(digits)?))
    } else if let Some(digits) = norm.strip_prefix("flow") {
        Ok(InstructionBuffer::FallThrough(depth(digits)?))
    } else {
        Err(invalid(format!(
            "invalid front policy '{token}', expected coupled, ibuf<N> or flow<N>"
        )))
    }
}

fn parse_power(token: &str) -> io::Result<bool> {
    match token.trim().to_ascii_lowercase().as_str() {
        "none" | "false" | "off" => Ok(false),
        "isolate" | "true" | "on" => Ok(true),
        other => Err(invalid(format!(
            "unknown power policy '{other}'; known: none, isolate"
        ))),
    }
}

fn parse_csr_path(token: &str) -> io::Result<bool> {
    match token.trim().to_ascii_lowercase().as_str() {
        "per-entry" | "perentry" => Ok(true),
        "sideband" => Ok(false),
        _ => Err(invalid(format!(
            "unknown csr path '{token}'; known: per-entry, sideband"
        ))),
    }
}

fn parse_mem(token: &str) -> io::Result<MemoryConfig> {
    let normalized = token.trim().to_ascii_lowercase();
    let parts: Vec<&str> = normalized.split(':').collect();
    match parts.as_slice() {
        [sb, fmt] if sb.starts_with("sb") => {
            let depth = sb
                .strip_prefix("sb")
                .unwrap_or_default()
                .parse::<u32>()
                .map_err(|_| invalid(format!("bad store buffer depth '{sb}'")))?;
            let lsu = match *fmt {
                "lsu" => true,
                "cq" => false,
                other => {
                    return Err(invalid(format!(
                        "unknown lsu format location '{other}'; known: lsu, cq"
                    )));
                }
            };
            Ok(MemoryConfig {
                store_buffer_depth: depth,
                format_in_lsu: lsu,
            })
        }
        _ => Err(invalid(format!(
            "invalid mem policy '{token}', expected sb<0|2|4>:<lsu|cq>"
        ))),
    }
}

fn parse_fpu(token: &str) -> io::Result<bool> {
    match token.trim().to_ascii_lowercase().as_str() {
        "serial" => Ok(false),
        "pipelined" => Ok(true),
        _ => Err(invalid(format!(
            "unknown fpu style '{token}'; known: serial, pipelined"
        ))),
    }
}

fn parse_issue(token: &str) -> io::Result<()> {
    if token.trim().eq_ignore_ascii_case("single") {
        Ok(())
    } else {
        Err(invalid(format!(
            "unknown issue policy '{token}'; known: single"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rtl_core::{Direction, Predecode};

    fn args(bpu: Option<&str>) -> PolicyArgs {
        PolicyArgs {
            profile: None,
            integer: IntegerArgs {
                pc_step: None,
                alu: None,
                mul: None,
                div: None,
            },
            bypass: None,
            cq_depth: None,
            power: None,
            csr_path: None,
            mem: None,
            fpu: None,
            front: None,
            issue: None,
            bpu: bpu.map(str::to_owned),
        }
    }

    #[test]
    fn front_requires_a_supported_depth_and_fetch_path() {
        let mut args = args(None);
        for (policy, depth) in [
            ("coupled", 0),
            ("ibuf0", 0),
            ("ibuf2", 2),
            ("ibuf4", 4),
            ("ibuf8", 8),
            ("flow2", 2),
            ("flow8", 8),
        ] {
            args.front = Some(policy.to_owned());
            assert_eq!(
                args.resolve(DesignTarget::Core, "riscv32i".parse().unwrap())
                    .unwrap()
                    .effective
                    .frontend
                    .buffer
                    .depth(),
                depth
            );
            assert_eq!(
                args.resolve(DesignTarget::Tile, "riscv32imc".parse().unwrap())
                    .unwrap()
                    .effective
                    .frontend
                    .buffer
                    .depth(),
                depth
            );
            assert!(args.integer_only().is_err());
        }
        args.front = Some("ibuf3".to_owned());
        assert!(
            args.resolve(DesignTarget::Core, "riscv32i".parse().unwrap())
                .is_err()
        );
    }

    #[test]
    fn resolve_keeps_off_and_compressed_policy() {
        assert!(
            args(Some("off"))
                .resolve(DesignTarget::Core, "riscv32i".parse().unwrap())
                .unwrap()
                .effective
                .frontend
                .bpu
                .is_none()
        );
        assert!(
            args(Some("off"))
                .resolve(DesignTarget::Core, "riscv32ic".parse().unwrap())
                .unwrap()
                .effective
                .frontend
                .bpu
                .is_none()
        );
        assert!(
            args(None)
                .resolve(DesignTarget::Core, "riscv32ic".parse().unwrap())
                .unwrap()
                .effective
                .frontend
                .bpu
                .is_none()
        );
        assert!(
            args(Some("bimodal:32:8"))
                .resolve(DesignTarget::Core, "riscv32ic".parse().unwrap())
                .unwrap()
                .effective
                .frontend
                .bpu
                .is_some()
        );
        let resolved = args(Some("gshare:32:8:6+ras:4+predecode:jal"))
            .resolve(DesignTarget::Core, "riscv32i".parse().unwrap())
            .unwrap();
        let bpu = resolved.effective.frontend.bpu.unwrap();
        assert_eq!(bpu.ras_depth, Some(4));
        assert_eq!(bpu.predecode, Predecode::Jal);
        assert_eq!(bpu.direction, Direction::GShare { history: 6 });
        assert!(bpu.pht_regs);
        assert_eq!(bpu.protection, 0);
        assert!(!bpu.ahead);
        assert!(!bpu.compact_target);
    }
}
