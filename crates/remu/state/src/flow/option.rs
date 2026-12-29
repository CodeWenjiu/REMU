use crate::{bus::BusOption, reg::RegOption};

#[derive(Debug, Clone, Default)]
pub struct StateOption {
    /// Bus Option
    pub bus: BusOption,

    /// Register Option
    pub reg: RegOption,
}
