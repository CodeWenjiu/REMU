pub mod back;
mod core;
pub mod fp;
pub mod front;
pub mod idu;
pub mod middle;
mod rvc;
pub mod signals;

use back::int::{AluStyle, DivStyle, MulStyle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BypassLevel {
    None,
    Commit,
    Execute,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Predecode {
    Off,
    Jal,
    Pair,
    Both,
}

pub use front::{BpuConfig, Direction, TaggedTable, TargetPolicy};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CorePolicy {
    pub alu: AluStyle,
    pub mul: MulStyle,
    pub div: DivStyle,
    pub bypass: BypassLevel,
    pub lsq_depth: u32,
    pub store_buffer_depth: u32,
    pub lsu_format_in_lsu: bool,
    pub per_entry_csr: bool,
    pub operand_isolation: bool,
    pub pipelined_fpu: bool,
    pub ibuf_depth: u32,
    pub bpu: Option<BpuConfig>,
}

impl CorePolicy {
    pub const BASELINE: Self = Self {
        alu: AluStyle::Compact,
        mul: MulStyle::Balanced,
        div: DivStyle::Restoring1b,
        bypass: BypassLevel::Execute,
        lsq_depth: 4,
        store_buffer_depth: 0,
        lsu_format_in_lsu: true,
        per_entry_csr: false,
        operand_isolation: true,
        pipelined_fpu: false,
        ibuf_depth: 0,
        bpu: Some(BpuConfig::BASELINE),
    };

    pub const FPGA: Self = Self {
        alu: AluStyle::Carry,
        mul: MulStyle::Dsp,
        ..Self::BASELINE
    };
}

pub use core::{Core, CoreIo, NzeaCore, NzeaCoreIo};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoreConfig {
    pub xlen: Xlen,
    pub policy: CorePolicy,
    pub reset_pc: u64,
    pub has_m: bool,
    pub has_c: bool,
    pub has_f: bool,
}

impl CoreConfig {
    pub const fn width(self) -> u32 {
        self.xlen.width()
    }
    pub fn op_width(self) -> u32 {
        back::int::Alu(self.xlen).op_width() + if self.has_m { 3 } else { 2 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Xlen {
    Rv32,
    Rv64,
}

impl Xlen {
    pub const fn width(self) -> u32 {
        match self {
            Self::Rv32 => 32,
            Self::Rv64 => 64,
        }
    }
}
