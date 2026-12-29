remu_macro::mod_prv!(isa);
remu_macro::mod_pub!(reg, v);

pub use isa::{
    Isa, RV32I, RV32I_zve32x_zvl128b, RV32IM, RV32IM_zve32x_zvl128b, RV32IMF, RV64I, RV64IM,
};

use std::str::FromStr;

use crate::Xlen;

pub trait IsaDef: 'static + Copy {
    type XLEN: Xlen;

    type FprState: reg::FpState;

    /// V extension options. Use [`NoV`](crate::isa::v::NoV) when disabled.
    type VConfig: crate::isa::v::VConfig;

    /// VLEN/8 in bytes; 0 when V is disabled.
    const VLENB: u32 = <Self::VConfig as crate::isa::v::VConfig>::VLENB;

    /// Low 32 bits of the `misa` CSR. The MXL field lives in bits [63:62] and
    /// is derived from [`XLEN`](Self::XLEN) (32 -> 01, 64 -> 10), never stored
    /// here — RV64's MXL does not fit in the low word.
    const MISA: u32;
    const HAS_M: bool;
    /// Canonical ISA string used by cosim model selection (e.g. `riscv32im`).
    const ISA_STR: &'static str;
    /// Spike's ISA spelling (e.g. `rv32im`).
    const SPIKE_ISA_STR: &'static str;
    const HAS_F: bool = <Self::FprState as reg::FpState>::ENABLED;
}

/// Extension suffix (parsed from the part after the first `_` in the ISA string).
/// Add new variants when supporting more extension combinations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExtensionSpec {
    #[default]
    None,
    /// Zve32x + Zvl128b (V extension, VLENB=16).
    Zve32xZvl128b,
}

impl FromStr for ExtensionSpec {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim();
        if s.is_empty() {
            return Ok(ExtensionSpec::None);
        }
        match s.to_ascii_lowercase().as_str() {
            "zve32x_zvl128b" => Ok(ExtensionSpec::Zve32xZvl128b),
            _ => Err(format!("Unrecognized extension spec: '{}'", s)),
        }
    }
}

/// Base ISA (XLEN + base extension letters), parsed directly from the ISA string.
///
/// We intentionally do **not** use target-lexicon for this: it has no
/// `riscv64i`/`riscv64im` variants (only gc/imac) and its vendor/os/abi triple
/// concept is meaningless for a bare-metal simulator. Add new variants here when
/// supporting more base ISAs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IsaBase {
    /// riscv32i
    Rv32I,
    /// riscv32im
    Rv32Im,
    Rv32Imf,
    /// riscv64i
    Rv64I,
    /// riscv64im
    Rv64Im,
}

impl IsaBase {
    /// XLEN in bits (32 or 64).
    #[inline]
    pub const fn xlen(self) -> u8 {
        match self {
            Self::Rv32I | Self::Rv32Im | Self::Rv32Imf => 32,
            Self::Rv64I | Self::Rv64Im => 64,
        }
    }
}

/// ISA selector: base ISA + optional extension spec. Parse with first `_` as
/// separator: prefix → [`IsaBase`], suffix → [`ExtensionSpec`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IsaSpec {
    /// Base ISA (e.g. riscv32im).
    pub base: IsaBase,
    /// Optional extensions (parsed from substring after first `_`).
    pub extensions: ExtensionSpec,
}

impl FromStr for IsaSpec {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim();
        let (prefix, suffix) = match s.split_once('_') {
            Some((p, suf)) => (p.trim(), suf.trim()),
            None => (s, ""),
        };

        // Accept both shorthand (`riscv32im`) and full-triple forms
        // (`riscv32im-unknown-none-elf`); the vendor/os/abi part is ignored for
        // bare-metal simulation, exactly like before.
        let arch = prefix.split('-').next().unwrap_or(prefix);
        let base = match arch.to_ascii_lowercase().as_str() {
            "riscv32i" => IsaBase::Rv32I,
            "riscv32im" => IsaBase::Rv32Im,
            "riscv32imf" => IsaBase::Rv32Imf,
            "riscv64i" => IsaBase::Rv64I,
            "riscv64im" => IsaBase::Rv64Im,
            other => {
                return Err(format!(
                    "unsupported base ISA '{other}'; supported: riscv32i, riscv32im, riscv32imf, riscv64i, riscv64im"
                ));
            }
        };

        let extensions = ExtensionSpec::from_str(suffix)?;

        Ok(IsaSpec { base, extensions })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(s: &str) -> IsaSpec {
        IsaSpec::from_str(s).unwrap()
    }

    #[test]
    fn parses_rv32_bases() {
        assert_eq!(parsed("riscv32imf-unknown-none-elf").base, IsaBase::Rv32Imf);
        assert_eq!(parsed("riscv32i").base, IsaBase::Rv32I);
        assert_eq!(parsed("riscv32im").base, IsaBase::Rv32Im);
    }

    #[test]
    fn parses_rv64_bases() {
        assert_eq!(parsed("riscv64i").base, IsaBase::Rv64I);
        assert_eq!(parsed("riscv64im").base, IsaBase::Rv64Im);
    }

    #[test]
    fn parses_full_triple_form() {
        // vendor/os/abi part is ignored for bare-metal simulation
        assert_eq!(parsed("riscv64im-unknown-none-elf").base, IsaBase::Rv64Im);
        assert_eq!(parsed("riscv32im-unknown-none-elf").base, IsaBase::Rv32Im);
    }

    #[test]
    fn names_extension_suffix() {
        let spec = parsed("riscv32i_zve32x_zvl128b");
        assert_eq!(spec.base, IsaBase::Rv32I);
        assert_eq!(spec.extensions, ExtensionSpec::Zve32xZvl128b);
    }

    #[test]
    fn xlen_matches_base() {
        assert_eq!(IsaBase::Rv32I.xlen(), 32);
        assert_eq!(IsaBase::Rv32Im.xlen(), 32);
        assert_eq!(IsaBase::Rv64I.xlen(), 64);
        assert_eq!(IsaBase::Rv64Im.xlen(), 64);
    }

    #[test]
    fn rejects_unknown_or_unsupported_bases() {
        for s in [
            "riscv32imac",
            "riscv32",
            "riscv64",
            "riscv64gc",
            "riscv64imac",
            "x86_64",
            "",
        ] {
            assert!(IsaSpec::from_str(s).is_err(), "{s:?} should be rejected");
        }
    }

    #[test]
    fn rejects_bad_suffix() {
        assert!(IsaSpec::from_str("riscv32im_zve32x_zvl128b_extra").is_err());
        assert!(IsaSpec::from_str("riscv64im_foo").is_err());
    }
}
