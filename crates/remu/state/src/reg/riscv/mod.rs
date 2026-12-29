//! RISC-V register state: Csr and RiscvReg.

remu_macro::mod_prv!(csr, riscv_reg);

pub use csr::Csr;
pub use riscv_reg::RiscvReg;
