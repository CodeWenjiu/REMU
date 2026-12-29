//! CSR kinds (enum + Mcause) and vector CSR state interface.

remu_macro::mod_prv!(vector);

pub use vector::{VectorCsrFields, VectorCsrState};

use strum::{Display, EnumString, FromRepr};

#[derive(Debug, PartialEq, Clone, Copy, Eq)]
#[repr(u32)]
pub enum Mcause {
    // Synchronous exceptions (bit 31 = 0)
    InstructionAddressMisaligned = 0,
    InstructionAccessFault = 1,
    IllegalInstruction = 2,
    Breakpoint = 3,
    LoadAddressMisaligned = 4,
    LoadAccessFault = 5,
    StoreAddressMisaligned = 6,
    StoreAccessFault = 7,
    EnvCallFromU = 8,
    EnvCallFromS = 9,
    EnvCallFromM = 11,
    InstructionPageFault = 12,
    LoadPageFault = 13,
    StorePageFault = 15,
    // Interrupts (bit 31 = 1)
    MachineSoftwareInterrupt = 0x8000_0003,
    MachineTimerInterrupt = 0x8000_0007,
    MachineExternalInterrupt = 0x8000_000B,
}

impl Mcause {
    #[inline(always)]
    pub fn to_u32(self) -> u32 {
        self as u32
    }
}

/// Interrupt line positions as they appear in `mie` / `mip` (RISC-V privileged).
pub mod irq {
    pub const SSIP: u32 = 1 << 1;
    pub const MSIP: u32 = 1 << 3;
    pub const STIP: u32 = 1 << 5;
    pub const MTIP: u32 = 1 << 7;
    pub const SEIP: u32 = 1 << 9;
    pub const MEIP: u32 = 1 << 11;

    /// Machine-level lines a platform can raise today.
    pub const MACHINE: u32 = MSIP | MTIP | MEIP;

    /// Bits software may write through `mip`; the rest are device-driven.
    pub const MIP_SOFTWARE_WRITABLE: u32 = SSIP;
}

/// Interrupt cause for a pending bit (`1 << irq`), or `None` if the line has no
/// machine-level cause in this implementation.
#[inline(always)]
pub fn irq_cause(bit: u32) -> Option<Mcause> {
    match bit {
        irq::MSIP => Some(Mcause::MachineSoftwareInterrupt),
        irq::MTIP => Some(Mcause::MachineTimerInterrupt),
        irq::MEIP => Some(Mcause::MachineExternalInterrupt),
        _ => None,
    }
}

#[derive(Debug, PartialEq, Clone, Copy, Eq, EnumString, Display, FromRepr)]
#[repr(u16)]
#[strum(ascii_case_insensitive)]
pub enum Csr {
    // Machine Information
    #[strum(to_string = "mvendorid")]
    Mvendorid = 0xF11,
    #[strum(to_string = "marchid")]
    Marchid = 0xF12,
    #[strum(to_string = "mimpid")]
    Mimpid = 0xF13,
    #[strum(to_string = "mhartid")]
    Mhartid = 0xF14,

    // Machine Trap Setup
    #[strum(to_string = "mstatus")]
    Mstatus = 0x300,
    #[strum(to_string = "misa")]
    Misa = 0x301,
    #[strum(to_string = "medeleg")]
    Medeleg = 0x302,
    #[strum(to_string = "mideleg")]
    Mideleg = 0x303,
    #[strum(to_string = "mie")]
    Mie = 0x304,
    #[strum(to_string = "mtvec")]
    Mtvec = 0x305,
    #[strum(to_string = "mcounteren")]
    Mcounteren = 0x306,

    // Machine Trap Handling
    #[strum(to_string = "mscratch")]
    Mscratch = 0x340,
    #[strum(to_string = "mepc")]
    Mepc = 0x341,
    #[strum(to_string = "mcause")]
    Mcause = 0x342,
    #[strum(to_string = "mtval")]
    Mtval = 0x343,
    #[strum(to_string = "mip")]
    Mip = 0x344,

    // Machine Counter/Timer (RV32: low 0xB00/0xB02, high 0xB80/0xB82)
    #[strum(to_string = "mcycle")]
    Mcycle = 0xB00,
    #[strum(to_string = "minstret")]
    Minstret = 0xB02,
    #[strum(to_string = "mcycleh")]
    Mcycleh = 0xB80,
    #[strum(to_string = "minstreth")]
    Minstreth = 0xB82,

    // Supervisor Trap Setup / Handling (ch2: U/S-mode switching)
    #[strum(to_string = "sstatus")]
    Sstatus = 0x100,
    #[strum(to_string = "sie")]
    Sie = 0x104,
    #[strum(to_string = "stvec")]
    Stvec = 0x105,
    #[strum(to_string = "sscratch")]
    Sscratch = 0x140,
    #[strum(to_string = "sepc")]
    Sepc = 0x141,
    #[strum(to_string = "scause")]
    Scause = 0x142,
    #[strum(to_string = "stval")]
    Stval = 0x143,
    #[strum(to_string = "sip")]
    Sip = 0x144,

    // Vector (Zve32x) CSRs
    #[strum(to_string = "vstart")]
    Vstart = 0x008,
    #[strum(to_string = "vxsat")]
    Vxsat = 0x009,
    #[strum(to_string = "vxrm")]
    Vxrm = 0x00A,
    #[strum(to_string = "vcsr")]
    Vcsr = 0x00F,
    #[strum(to_string = "vl")]
    Vl = 0xC20,
    #[strum(to_string = "vtype")]
    Vtype = 0xC21,
    #[strum(to_string = "vlenb")]
    Vlenb = 0xC22,
}

impl Csr {
    #[inline(always)]
    pub fn addr(self) -> u16 {
        self as u16
    }

    /// CSR number accesses vector architectural state; illegal when `mstatus.VS` = Off.
    #[inline(always)]
    pub fn illegal_when_vs_off(self) -> bool {
        matches!(
            self,
            Self::Vstart
                | Self::Vxsat
                | Self::Vxrm
                | Self::Vcsr
                | Self::Vl
                | Self::Vtype
                | Self::Vlenb
        )
    }

    /// Mask for difftest: bits to compare. 0 = skip this CSR (platform/impl-defined or counter).
    /// Compare passes when (ref_val & mask) == (dut_val & mask).
    #[inline(always)]
    pub fn diff_mask(self) -> u32 {
        use Csr::*;
        match self {
            Mvendorid | Marchid | Mimpid | Mhartid => 0,
            Mstatus => {
                // RV32: mask off SD (bit 31) and WPRI/reserved. Compare MIE, MPIE, MPP, and VS [10:9]
                // (remu models VS/SD updates for vector; VS was previously ignored and hid mismatches).
                0x0000_1E88
            }
            Misa | Mie | Mtvec | Mscratch | Mepc | Mcause | Mtval | Mip => 0xFFFF_FFFF,
            // S-mode CSRs. NOTE: not in `CSRS_FOR_DIFFTEST_BASE` today: the
            // difftest reference (Spike) is configured with a pure-M ISA
            // (`rv32im`/`rv64im`), where Spike's sstatus view excludes the
            // SIE/SPIE/SPP bits (its `sstatus_write_mask` is gated on
            // `extension_enabled('S')`), so these are not comparable until the
            // reference runs with S — then these masks are the contract:
            // sstatus compares only the S-mode fields (SD is implementation-
            // summarized, like mstatus), sie/sip their view bits.
            Sstatus => 0x0000_0122,
            Sie => 0x0000_0222,
            Sip => 0x0000_0222,
            Stvec | Sscratch | Sepc | Scause | Stval => 0xFFFF_FFFF,
            Medeleg | Mideleg | Mcounteren => 0,
            Mcycle | Minstret | Mcycleh | Minstreth => 0,
            Vstart | Vl | Vtype => 0xFFFF_FFFF,
            Vxsat => 0x1,
            Vxrm => 0x3,
            Vcsr => 0x7,
            Vlenb => 0xFFFF_FFFF,
        }
    }
}

// Difftest CSR lists: incremental. All ISAs get the base; extensions (e.g. V) add their slices.

use Csr::*;

/// Base CSRs for difftest (all ISAs): Misa + machine trap/state. Always included.
/// S-mode CSRs are deliberately *not* here: the difftest reference (Spike) is
/// configured with a pure-M ISA, where its sstatus/sie/sip views differ from
/// remu's U/S-mode views (see `diff_mask()`). M-mode apps never touch them.
pub const CSRS_FOR_DIFFTEST_BASE: &[Csr] = &[
    Misa, Mstatus, Mie, Mtvec, Mscratch, Mepc, Mcause, Mtval, Mip,
];

#[cfg(test)]
mod tests {
    use super::Csr;

    #[test]
    fn parses_csr_names_case_insensitively() {
        assert_eq!("mstatus".parse::<Csr>().unwrap(), Csr::Mstatus);
        assert_eq!("MSTATUS".parse::<Csr>().unwrap(), Csr::Mstatus);
        assert_eq!("vlenb".parse::<Csr>().unwrap(), Csr::Vlenb);
    }
}
