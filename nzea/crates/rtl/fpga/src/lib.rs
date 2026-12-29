mod board;
pub use board::BoardLogic;
pub mod boards;
pub mod boot;
pub mod clocks;
pub mod ddr3;
mod error;
pub mod ila;
pub mod ip;
pub mod memory;
pub mod pads;
pub mod xdc;

pub use boards::lxb_artix7::{BoardClock, BoardXdc};
pub use clocks::{Clocks, Materialized};
pub use error::{Error, ErrorKind};
pub use ip::clocking_wizard::{
    ClockOut, ClockPlan, ClockPrimitive, ClockingWizard, ClockingWizardParameter,
    ClockingWizardRegistry, IpArtifacts, MmcmOutput, MmcmSolution,
};
pub use xdc::{XdcFile, XdcRegistry};
