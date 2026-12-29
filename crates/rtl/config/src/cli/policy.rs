use super::{invalid, require_unset};
use crate::{AluStyle, BypassLevel, DivStyle, MulStyle, PcStep};
use std::io;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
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

    pub fn name(self) -> &'static str {
        match self {
            Self::Baseline => "baseline",
            Self::Area => "area",
            Self::Ppa => "ppa",
            Self::Freq => "freq",
            Self::Ipc => "ipc",
        }
    }
}

#[derive(clap::Args, Default)]
pub struct IntegerArgs {
    #[arg(long, value_enum, alias = "pcStep")]
    pub pc_step: Option<PcStep>,
    #[arg(long, value_enum)]
    pub alu: Option<AluStyle>,
    #[arg(long, value_enum)]
    pub mul: Option<MulStyle>,
    #[arg(long, value_enum)]
    pub div: Option<DivStyle>,
}

#[derive(clap::Args, Default)]
pub struct PolicyArgs {
    #[arg(long, value_name = "baseline|area|ppa|freq|ipc", value_parser = Profile::parse)]
    pub profile: Option<Profile>,
    #[command(flatten)]
    pub integer: IntegerArgs,
    #[arg(long, value_enum)]
    pub bypass: Option<BypassLevel>,
    #[arg(
        long,
        visible_alias = "lsq-depth",
        aliases = ["lsqDepth", "cqDepth"],
        value_name = "0|2|4|8"
    )]
    pub cq_depth: Option<u32>,
    #[arg(long, value_name = "none|isolate")]
    pub power: Option<String>,
    #[arg(long, alias = "csrPath", value_name = "per-entry|sideband")]
    pub csr_path: Option<String>,
    #[arg(long, value_name = "sb<0|2|4>:<lsu|cq>")]
    pub mem: Option<String>,
    #[arg(long, value_name = "serial|pipelined")]
    pub fpu: Option<String>,
    #[arg(long, value_name = "coupled|ibuf<N>|flow<N>")]
    pub front: Option<String>,
    #[arg(long, value_name = "single")]
    pub issue: Option<String>,
    #[arg(long, value_name = "off|bimodal|gshare|tage[+option:value]*")]
    pub bpu: Option<String>,
}

impl PolicyArgs {
    pub fn profile_name(&self) -> &str {
        self.profile.unwrap_or(Profile::Baseline).name()
    }

    pub fn integer_only(&self) -> io::Result<&IntegerArgs> {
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
}
