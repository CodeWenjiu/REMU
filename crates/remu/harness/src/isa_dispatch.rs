//! Classify [`IsaSpec`](remu_isa::isa::IsaSpec) for the **remu** simulator backend (full matrix).
//!
//! Dispatch table for the remu backend; cosim uses [`CosimIsaKind`](remu_simulator_cosim::CosimIsaKind).

use remu_isa::isa::{ExtensionSpec, IsaBase, IsaSpec};

/// Every ISA combination the remu CPU model can run today.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RemuIsaKind {
    Rv32I,
    Rv32Im,
    Rv32Imf,
    Rv32IZve32xZvl128b,
    Rv32ImZve32xZvl128b,
    Rv64I,
    Rv64Im,
}

impl RemuIsaKind {
    pub fn from_isa_spec_or_panic(spec: &IsaSpec) -> Self {
        use IsaBase::*;
        match (spec.base, spec.extensions) {
            (Rv32I, ExtensionSpec::None) => Self::Rv32I,
            (Rv32Imf, ExtensionSpec::None) => Self::Rv32Imf,
            (Rv32Im, ExtensionSpec::None) => Self::Rv32Im,
            (Rv32I, ExtensionSpec::Zve32xZvl128b) => Self::Rv32IZve32xZvl128b,
            (Rv32Im, ExtensionSpec::Zve32xZvl128b) => Self::Rv32ImZve32xZvl128b,
            (Rv64I, ExtensionSpec::None) => Self::Rv64I,
            (Rv64Im, ExtensionSpec::None) => Self::Rv64Im,
            (base, ext) => {
                panic!("unsupported ISA for remu simulator: base={base:?}, extensions={ext:?}")
            }
        }
    }
}
