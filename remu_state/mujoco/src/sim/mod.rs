//! Simulation core and sensor models over one engine session.

remu_macro::mod_pub!(crate, flow);
remu_macro::mod_prv!(arm_core, scan, snapshot);

pub use arm_core::ArmCore;
pub use flow::{
    MOTION_BLOCKED, MOTION_MAX_POINTS, MOTION_PENDING, MOTION_REACHED, MOTION_RUNNING,
    MOTION_UNREACHABLE, MotionCommand, MotionHost, ObstacleCommand,
};
pub use scan::{ScanParams, Scanner};
pub use snapshot::ArmSnapshot;
