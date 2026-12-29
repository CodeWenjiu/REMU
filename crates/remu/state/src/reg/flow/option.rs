#[derive(Debug, Clone)]
pub struct RegOption {
    pub init_pc: u32,
}

impl Default for RegOption {
    fn default() -> Self {
        Self {
            init_pc: remu_platform::RAM_BASE as u32,
        }
    }
}
