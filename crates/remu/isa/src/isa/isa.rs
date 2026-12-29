//! Type-level ISA identity: machine word + extension bits + V layout.
//!
//! One `Isa` type, one `IsaDef` impl, explicit aliases. `if I::HAS_M` folds per
//! instantiation; adding an ISA is one alias plus one dispatch arm.

#![allow(non_camel_case_types)]

use core::marker::PhantomData;

use crate::Xlen;
use crate::isa::IsaDef;
use crate::isa::reg::{FpRegs, FpState};
use crate::isa::v::{NoV, VConfig, Zve32xZvl128b};

#[derive(Clone, Copy)]
pub struct Isa<W: Xlen, const M: bool = false, V: VConfig = NoV, F: FpState = ()>(
    PhantomData<(W, V, F)>,
);

pub type RV32I = Isa<u32>;
pub type RV32IM = Isa<u32, true>;
pub type RV32IMF = Isa<u32, true, NoV, FpRegs>;
pub type RV32I_zve32x_zvl128b = Isa<u32, false, Zve32xZvl128b>;
pub type RV32IM_zve32x_zvl128b = Isa<u32, true, Zve32xZvl128b>;
pub type RV64I = Isa<u64>;
pub type RV64IM = Isa<u64, true>;

const I_BIT: u32 = 1 << 8;
const M_BIT: u32 = 1 << 12;

impl<W: Xlen, const M: bool, V: VConfig, F: FpState> Isa<W, M, V, F> {
    pub const fn misa() -> u32 {
        let mxl = match W::BITS {
            32 => 0x4000_0000,
            64 => 0,
            _ => panic!("unsupported XLEN"),
        };
        mxl | I_BIT | ((F::ENABLED as u32) << 5) | if M { M_BIT } else { 0 }
    }

    pub const fn has_m() -> bool {
        M
    }

    pub const fn isa_str() -> &'static str {
        Self::strings().0
    }

    pub const fn spike_isa_str() -> &'static str {
        Self::strings().1
    }

    const fn strings() -> (&'static str, &'static str) {
        if F::ENABLED {
            assert!(W::BITS == 32 && M && V::VLENB == 0);
            return ("riscv32imf", "rv32imf");
        }
        match (W::BITS, M, V::VLENB) {
            (32, false, 0) => ("riscv32i", "rv32i"),
            (32, true, 0) => ("riscv32im", "rv32im"),
            (32, false, 16) => ("riscv32i_zve32x_zvl128b", "rv32i_zve32x_zvl128b"),
            (32, true, 16) => ("riscv32im_zve32x_zvl128b", "rv32im_zve32x_zvl128b"),
            (64, false, 0) => ("riscv64i", "rv64i"),
            (64, true, 0) => ("riscv64im", "rv64im"),
            (64, false, 16) => ("riscv64i_zve32x_zvl128b", "rv64i_zve32x_zvl128b"),
            (64, true, 16) => ("riscv64im_zve32x_zvl128b", "rv64im_zve32x_zvl128b"),
            _ => panic!("unsupported ISA combination"),
        }
    }
}

impl<W: Xlen + 'static, const M: bool, V: VConfig, F: FpState> IsaDef for Isa<W, M, V, F> {
    type XLEN = W;
    type FprState = F;
    type VConfig = V;

    const MISA: u32 = Self::misa();
    const HAS_M: bool = Self::has_m();
    const ISA_STR: &'static str = Self::isa_str();
    const SPIKE_ISA_STR: &'static str = Self::spike_isa_str();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attributes_follow_the_parameters() {
        assert_eq!(RV32IMF::misa(), 0x4000_1120);
        assert_eq!(RV32IMF::isa_str(), "riscv32imf");
        assert_eq!(size_of::<<RV32IM as IsaDef>::FprState>(), 0);
        assert_eq!(RV32I::misa(), 0x4000_0100);
        assert_eq!(RV32IM::misa(), 0x4000_1100);
        assert_eq!(RV64IM::misa(), 0x0000_1100);

        assert_eq!(RV32IM::isa_str(), "riscv32im");
        assert_eq!(RV64I::isa_str(), "riscv64i");
        assert_eq!(RV32IM::spike_isa_str(), "rv32im");
        assert_eq!(RV32IM_zve32x_zvl128b::isa_str(), "riscv32im_zve32x_zvl128b");

        const { assert!(!RV32I::has_m()) };
        const { assert!(RV32IM::has_m()) };
    }

    #[test]
    fn rv_isa_exposes_the_same_values() {
        assert_eq!(<RV32IM as IsaDef>::MISA, RV32IM::misa());
        assert_eq!(<RV32IM as IsaDef>::ISA_STR, RV32IM::isa_str());
        assert_eq!(<RV32IM as IsaDef>::SPIKE_ISA_STR, RV32IM::spike_isa_str());
        const { assert!(<RV32IM as IsaDef>::HAS_M) };
    }
}
