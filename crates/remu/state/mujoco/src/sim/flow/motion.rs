//! Host-side motion mailbox shared by the arm view and the motion device.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

/// Waypoint capacity. Must match the motion device's register window and the
/// HAL's `MOTION_MAX_POINTS`.
pub const MOTION_MAX_POINTS: usize = 8;

/// Command/status bits of the motion device's STATUS register.
pub const MOTION_PENDING: u32 = 1 << 0;
pub const MOTION_RUNNING: u32 = 1 << 1;
pub const MOTION_REACHED: u32 = 1 << 2;
pub const MOTION_BLOCKED: u32 = 1 << 3;
pub const MOTION_UNREACHABLE: u32 = 1 << 4;

/// Latest commanded path, world-frame meters. Empty = no task; one point =
/// endpoint; more = a polyline the executor interpolates.
#[derive(Clone, Default)]
pub struct MotionCommand {
    pub seq: u32,
    pub points: Vec<[f64; 3]>,
}

/// Two-port mailbox: the arm view publishes commands and reads status; the
/// motion device latches commands and writes status/ack. The command has
/// multiple readers (view, device, host HAL), so it is a small mutex rather
/// than a single-reader triple buffer.
pub struct MotionHost {
    command: Mutex<MotionCommand>,
    seq: AtomicU32,
    status: AtomicU32,
    ack: AtomicU32,
}

impl Default for MotionHost {
    fn default() -> Self {
        Self::new()
    }
}

impl MotionHost {
    pub fn new() -> Self {
        Self {
            command: Mutex::new(MotionCommand::default()),
            seq: AtomicU32::new(0),
            status: AtomicU32::new(0),
            ack: AtomicU32::new(0),
        }
    }

    /// Publish a new path (empty clears it); returns its generation. A new
    /// command starts as `PENDING` until the executor acknowledges it.
    pub fn publish(&self, mut points: Vec<[f64; 3]>) -> u32 {
        points.truncate(MOTION_MAX_POINTS);
        let seq = self.seq.fetch_add(1, Ordering::AcqRel) + 1;
        let status = if points.is_empty() {
            0
        } else {
            MOTION_PENDING
        };
        self.status.store(status, Ordering::Release);
        *self.command.lock().expect("motion command mutex") = MotionCommand { seq, points };
        seq
    }

    pub fn command(&self) -> MotionCommand {
        self.command.lock().expect("motion command mutex").clone()
    }

    pub fn status(&self) -> u32 {
        self.status.load(Ordering::Acquire)
    }

    pub fn set_status(&self, status: u32) {
        self.status.store(status, Ordering::Release);
    }

    pub fn ack(&self, seq: u32) {
        self.ack.store(seq, Ordering::Release);
    }

    pub fn ack_seq(&self) -> u32 {
        self.ack.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publish_bumps_the_sequence_and_caps_points() {
        let host = MotionHost::new();
        assert_eq!(host.command().seq, 0);
        assert_eq!(host.publish(vec![[1.0, 2.0, 3.0]]), 1);
        assert_eq!(host.command().seq, 1);
        assert_eq!(host.command().points, vec![[1.0, 2.0, 3.0]]);
        assert_eq!(host.status(), MOTION_PENDING);

        let many = vec![[0.0; 3]; MOTION_MAX_POINTS + 4];
        assert_eq!(host.publish(many), 2);
        assert_eq!(host.command().points.len(), MOTION_MAX_POINTS);
    }

    #[test]
    fn clearing_resets_the_status_and_ack_tracks_the_consumer() {
        let host = MotionHost::new();
        host.publish(vec![[0.0; 3]]);
        host.ack(1);
        assert_eq!(host.ack_seq(), 1);
        host.publish(Vec::new());
        assert_eq!(host.status(), 0);
        assert!(host.command().points.is_empty());
    }
}
