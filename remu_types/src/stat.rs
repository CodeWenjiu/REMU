//! Platform-declared statistics and the destination the frontend renders them
//! to. These types sit between the simulator (which owns the values) and the
//! tracer (which decides how to display or export them).

use crate::StatKind;

#[derive(Debug, Clone)]
pub enum StatEntry {
    /// Raw platform counter (e.g. a cosim RTL VPI signal).
    Counter { name: String, value: u64 },
    /// Value derived from raw counters (e.g. IPC, mispredict rate).
    Derived {
        name: String,
        /// Finite value, or `None` when the expression is unavailable.
        value: Option<f64>,
        /// Unit suffix used by the display form.
        unit: String,
        /// Decimal places used by the display form.
        digits: u32,
        /// Exact display form; unavailable values keep their reason here.
        display: String,
    },
}

impl StatEntry {
    pub fn name(&self) -> String {
        match self {
            Self::Counter { name, .. } | Self::Derived { name, .. } => name.clone(),
        }
    }

    pub fn format(&self) -> String {
        match self {
            Self::Counter { value, .. } => value.to_string(),
            Self::Derived { display, .. } => display.clone(),
        }
    }

    /// Whether this entry is a raw counter or a derived value.
    pub fn kind(&self) -> StatKind {
        match self {
            Self::Counter { .. } => StatKind::Raw,
            Self::Derived { .. } => StatKind::Derived,
        }
    }
}

/// One group of entries as the platform classifies them (e.g. one schema
/// region): the frontend renders one titled block or one JSON group per entry,
/// in the order given, and reclassifies nothing.
#[derive(Debug, Clone)]
pub struct StatGroup {
    /// Group name (e.g. a declaration's region name); empty when the platform
    /// declares no groups.
    pub name: String,
    /// One-line help for the group (e.g. a region doc); may be empty.
    pub doc: String,
    pub entries: Vec<StatEntry>,
}
