remu_macro::mod_pub!(execute, int, mem);
remu_macro::mod_prv!(mmio);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BypassLevel {
    None,
    Commit,
    Execute,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackendConfig {
    pub bypass: BypassLevel,
    pub cq_depth: u32,
    pub per_entry_csr: bool,
}

impl BackendConfig {
    pub fn validate(self, isa: crate::Isa) -> Result<(), String> {
        crate::validate_depth("completion queue depth", self.cq_depth)?;
        // The in-flight count includes the execute slot ahead of the queue.
        remu_macro::require!(
            !isa.has_f || self.cq_depth + 1 < (1 << crate::fp::OUTSTANDING_BITS),
            "completion queue and execute slot exceed the FPU outstanding counter"
        );
        Ok(())
    }
}
