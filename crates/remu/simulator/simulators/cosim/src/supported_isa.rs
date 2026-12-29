//! Which [`IsaSpec`](remu_isa::isa::IsaSpec) values the cosim Verilated backend accepts.

use remu_isa::isa::{ExtensionSpec, IsaBase, IsaSpec};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CosimIsaKind {
    Rv32I,
    Rv32Im,
    Rv32Imf,
    Rv64I,
    Rv64Im,
}

impl CosimIsaKind {
    pub fn from_isa_spec_or_panic(spec: &IsaSpec) -> Self {
        Self::try_from_isa_spec(spec).unwrap_or_else(|| {
            panic!(
                "cosim supports riscv32i/riscv32im/riscv32imf/riscv64i/riscv64im only; got base={:?}, extensions={:?}",
                spec.base, spec.extensions
            )
        })
    }

    /// `None` if this ISA is not supported on cosim.
    pub fn try_from_isa_spec(spec: &IsaSpec) -> Option<Self> {
        match (spec.base, spec.extensions) {
            (IsaBase::Rv32I, ExtensionSpec::None) => Some(Self::Rv32I),
            (IsaBase::Rv32Imf, ExtensionSpec::None) => Some(Self::Rv32Imf),
            (IsaBase::Rv32Im, ExtensionSpec::None) => Some(Self::Rv32Im),
            (IsaBase::Rv64I, ExtensionSpec::None) => Some(Self::Rv64I),
            (IsaBase::Rv64Im, ExtensionSpec::None) => Some(Self::Rv64Im),
            _ => None,
        }
    }
}
