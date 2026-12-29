remu_macro::mod_prv!(board, error);
remu_macro::mod_pub!(boards, boot, clocks, ddr3, ila, ip, memory, pads, xdc);

pub use board::BoardLogic;
pub use boards::lxb_artix7::{BoardClock, BoardXdc};
pub use clocks::{Clocks, Materialized};
pub use error::{Error, ErrorKind};
pub use ip::clocking_wizard::{
    ClockOut, ClockPlan, ClockPrimitive, ClockingWizard, ClockingWizardParameter,
    ClockingWizardRegistry, IpArtifacts, MmcmOutput, MmcmSolution,
};
pub use xdc::{XdcFile, XdcRegistry};
