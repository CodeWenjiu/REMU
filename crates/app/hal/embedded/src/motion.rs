//! Motion task device: the command/status registers the arm view publishes
//! and the app consumes.

use core::ptr::{read_volatile, write_volatile};

use crate::addresses::MOTION_BASE;

/// Waypoint capacity; must match the motion device and the host HAL.
pub const MOTION_MAX_POINTS: usize = 8;

/// Command/status bits of the motion device's STATUS register.
pub const MOTION_PENDING: u32 = 1 << 0;
pub const MOTION_RUNNING: u32 = 1 << 1;
pub const MOTION_REACHED: u32 = 1 << 2;
pub const MOTION_BLOCKED: u32 = 1 << 3;
pub const MOTION_UNREACHABLE: u32 = 1 << 4;

const REG_SEQ: usize = 0x00;
const REG_COUNT: usize = 0x04;
const REG_STATUS: usize = 0x08;
const REG_ACK_SEQ: usize = 0x0c;
const REG_POINTS: usize = 0x10;

/// A consistent command snapshot: reading `SEQ` latches the latest path in the
/// device, and the following `COUNT`/`POINTS` reads come from that latch.
#[derive(Clone, Copy, Default)]
pub struct MotionPath {
    pub seq: u32,
    pub count: usize,
    pub points: [[f32; 3]; MOTION_MAX_POINTS],
}

pub fn read_motion() -> MotionPath {
    let seq = read_reg(REG_SEQ);
    let count = (read_reg(REG_COUNT) as usize).min(MOTION_MAX_POINTS);
    let mut points = [[0.0; 3]; MOTION_MAX_POINTS];
    for (i, point) in points.iter_mut().enumerate().take(count) {
        for (j, component) in point.iter_mut().enumerate() {
            *component = f32::from_bits(read_reg(REG_POINTS + 4 * (3 * i + j)));
        }
    }
    MotionPath { seq, count, points }
}

/// Report executor state to the upper layer.
pub fn write_motion_status(status: u32) {
    unsafe { write_volatile((MOTION_BASE + REG_STATUS) as *mut u32, status) }
}

/// Acknowledge the command generation just read.
pub fn write_motion_ack(seq: u32) {
    unsafe { write_volatile((MOTION_BASE + REG_ACK_SEQ) as *mut u32, seq) }
}

fn read_reg(offset: usize) -> u32 {
    unsafe { read_volatile((MOTION_BASE + offset) as *const u32) }
}
