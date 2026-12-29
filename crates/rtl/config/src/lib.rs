#[cfg(feature = "cli")]
remu_macro::mod_pub!(cli);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "cli", derive(clap::ValueEnum))]
pub enum PcStep {
    Native,
    Prefix,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "cli", derive(clap::ValueEnum))]
pub enum AluStyle {
    Compact,
    Carry,
    Fast,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "cli", derive(clap::ValueEnum))]
pub enum MulStyle {
    Balanced,
    DeepPipe,
    Dsp,
    Iterative,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "cli", derive(clap::ValueEnum))]
pub enum DivStyle {
    #[cfg_attr(feature = "cli", value(name = "restoring1b"))]
    Restoring1b,
    EarlyOut,
    Radix4,
}

impl MulStyle {
    pub const fn stages(self) -> u32 {
        match self {
            Self::Balanced | Self::DeepPipe | Self::Dsp => 3,
            Self::Iterative => 0,
        }
    }

    pub const fn pipelined(self) -> bool {
        self.stages() != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "cli", derive(clap::ValueEnum))]
pub enum BypassLevel {
    None,
    Commit,
    Execute,
}
