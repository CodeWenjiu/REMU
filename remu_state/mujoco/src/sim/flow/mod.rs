//! Runtime commands published to the simulation loop.

remu_macro::mod_prv!(command, motion);

pub use command::ObstacleCommand;
pub use motion::{
    MOTION_BLOCKED, MOTION_MAX_POINTS, MOTION_PENDING, MOTION_REACHED, MOTION_RUNNING,
    MOTION_UNREACHABLE, MotionCommand, MotionHost,
};
