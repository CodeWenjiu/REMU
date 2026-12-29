pub mod back;
mod core;
pub mod fp;
pub mod front;
pub mod idu;
mod isa;
pub mod middle;
mod pc;
mod rvc;
pub mod signals;

use back::int::{AluStyle, DivStyle, MulStyle};
use nzea_macro::require;

pub use back::{BackendConfig, BypassLevel, mem::MemoryConfig};
pub use core::{Core, CoreIo, NzeaCore, NzeaCoreIo};
pub use front::{
    BpuConfig, Direction, FrontendConfig, InstructionBuffer, Predecode, TaggedTable, TargetPolicy,
};
pub use isa::{Isa, Xlen};
pub use pc::PcStep;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Implementation {
    pub pc_step: PcStep,
    pub alu: AluStyle,
    pub mul: MulStyle,
    pub div: DivStyle,
    pub operand_isolation: bool,
    pub pipelined_fpu: bool,
}

impl Implementation {
    const fn for_fpga(mut self) -> Self {
        self.pc_step = PcStep::Native;
        self.alu = AluStyle::Carry;
        if matches!(self.mul, MulStyle::Balanced) {
            self.mul = MulStyle::Dsp;
        }
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CorePolicy {
    pub frontend: FrontendConfig,
    pub backend: BackendConfig,
    pub memory: MemoryConfig,
    pub implementation: Implementation,
}

impl CorePolicy {
    pub const BASELINE: Self = Self {
        frontend: FrontendConfig {
            buffer: InstructionBuffer::Coupled,
            bpu: Some(BpuConfig::BASELINE),
        },
        backend: BackendConfig {
            bypass: BypassLevel::Execute,
            cq_depth: 4,
            per_entry_csr: false,
        },
        memory: MemoryConfig {
            store_buffer_depth: 0,
            format_in_lsu: true,
        },
        implementation: Implementation {
            pc_step: PcStep::Prefix,
            alu: AluStyle::Compact,
            mul: MulStyle::Balanced,
            div: DivStyle::Restoring1b,
            operand_isolation: true,
            pipelined_fpu: false,
        },
    };

    pub const FPGA: Self = Self {
        implementation: Self::BASELINE.implementation.for_fpga(),
        ..Self::BASELINE
    };

    #[must_use]
    pub const fn for_fpga(mut self) -> Self {
        self.implementation = self.implementation.for_fpga();
        if let Some(bpu) = &mut self.frontend.bpu
            && bpu.targets <= 4
        {
            bpu.btb_regs = true;
        }
        if self.backend.cq_depth > 0 && self.memory.store_buffer_depth == 0 {
            self.memory.format_in_lsu = false;
        }
        self
    }

    pub fn validate(self, isa: Isa) -> Result<(), String> {
        self.frontend.validate(isa)?;
        self.backend.validate(isa)?;
        self.memory.validate(self.backend.cq_depth)
    }
}

fn validate_depth(name: &str, depth: u32) -> Result<(), String> {
    require!(
        depth == 0 || (depth >= 2 && depth.is_power_of_two()),
        "{name} must be 0 or a power of two of at least 2, got {depth}"
    );
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoreConfig {
    pub isa: Isa,
    pub policy: CorePolicy,
    pub reset_pc: u64,
}

impl CoreConfig {
    pub const fn width(self) -> u32 {
        self.isa.xlen.width()
    }

    pub fn op_width(self) -> u32 {
        back::int::Alu(self.isa.xlen).op_width() + if self.isa.has_m { 3 } else { 2 }
    }

    pub fn validate(self) -> Result<(), String> {
        self.isa.validate()?;
        let alignment = 1 << self.isa.instruction_shift();
        require!(
            self.reset_pc.is_multiple_of(alignment)
                && self.reset_pc <= (u64::MAX >> (64 - self.width())),
            "reset PC must fit XLEN and respect instruction alignment"
        );
        self.policy.validate(self.isa)
    }
}
