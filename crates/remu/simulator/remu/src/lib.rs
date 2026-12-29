remu_macro::mod_pub!(crate, riscv);
remu_macro::mod_prv!(icache, simulator);

pub(crate) use simulator::ExecuteContext;
pub use simulator::SimulatorRemu;
