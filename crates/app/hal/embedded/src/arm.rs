//! Arm device (MMIO): actuator targets, commit, and state readback.
//!
//! The device drives a MuJoCo model (built-in toy arm, or a real model when
//! the host ran with `REMU_ARM_MODEL`); each commit advances the simulation
//! and publishes a frame to the armview monitor window. Register layout
//! matches `remu_state`'s arm device (`bus/device/arm.rs`). `NU`/`NQ` report
//! the loaded model's target and joint counts.

use crate::addresses::ARM_BASE;
use core::ptr::{read_volatile, write_volatile};

pub use remu_platform::arm::{MAX_QPOS as ARM_QPOS_MAX, MAX_TARGETS as ARM_TARGETS_MAX};
use remu_platform::arm::{
    REG_COMMIT, REG_COMMITS, REG_NQ, REG_NU, REG_QPOS, REG_QPOS_10, REG_STATUS, REG_STEPS,
    REG_TARGET, REG_TIME, REG_TIMESTEP,
};

/// Actuator target count of the loaded model (joints, plus one gripper
/// channel for models that have one).
#[inline]
pub fn read_nu() -> u32 {
    unsafe { read_volatile((ARM_BASE + REG_NU) as *const u32) }
}

/// Joint position count of the loaded model.
#[inline]
pub fn read_nq() -> u32 {
    unsafe { read_volatile((ARM_BASE + REG_NQ) as *const u32) }
}

/// Set one actuator target; applied by the next [`commit`]. For joint servos
/// the value is the joint angle (radians); a gripper channel uses the model's
/// own range (e.g. 0..255, 255 = open, for a Panda).
#[inline]
pub fn set_target(channel: usize, value: f32) {
    if channel < ARM_TARGETS_MAX {
        unsafe {
            write_volatile(
                (ARM_BASE + REG_TARGET + channel * 4) as *mut u32,
                value.to_bits(),
            )
        }
    }
}

/// Apply the targets and advance the simulation by `steps` microsteps,
/// publishing a new frame to the monitor window.
#[inline]
pub fn commit() {
    unsafe { write_volatile((ARM_BASE + REG_COMMIT) as *mut u32, 1) }
}

/// Set the physics microsteps per commit (clamped to ≥ 1; the default of 16
/// uses as much simulated time as possible per 60 Hz frame at a 1 ms
/// timestep — read [`read_timestep`] to scale for other models).
#[inline]
pub fn set_steps(steps: u32) {
    unsafe { write_volatile((ARM_BASE + REG_STEPS) as *mut u32, steps) }
}

/// Read a joint position (radians) as of the last commit.
#[inline]
pub fn read_qpos(joint: usize) -> f32 {
    let offset = match joint {
        0..10 => REG_QPOS + joint * 4,
        10 => REG_QPOS_10,
        _ => return 0.0,
    };
    f32::from_bits(unsafe { read_volatile((ARM_BASE + offset) as *const u32) })
}

/// Simulated time (seconds) as of the last commit.
#[inline]
pub fn read_time() -> f32 {
    f32::from_bits(unsafe { read_volatile((ARM_BASE + REG_TIME) as *const u32) })
}

/// Number of completed commits (wrapping u32).
#[inline]
pub fn read_commits() -> u32 {
    unsafe { read_volatile((ARM_BASE + REG_COMMITS) as *const u32) }
}

/// Model timestep (seconds); pick `steps` so one commit covers ~16 ms.
#[inline]
pub fn read_timestep() -> f32 {
    f32::from_bits(unsafe { read_volatile((ARM_BASE + REG_TIMESTEP) as *const u32) })
}

/// Whether the armview monitor window is currently open.
///
/// Returns `false` once the window is closed (or if it could not be opened),
/// so demo controllers can stop and exit instead of controlling with no
/// visible monitor — the arm-device counterpart of `display_alive`.
#[inline]
pub fn armview_alive() -> bool {
    unsafe { read_volatile((ARM_BASE + REG_STATUS) as *const u32) & 1 != 0 }
}
