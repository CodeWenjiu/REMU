//! Motion task backend for the native host: the same command/status surface
//! as the embedded device, over the in-process mailbox shared with armview.

use std::sync::{Arc, OnceLock};

use remu_state_mujoco::MotionHost;

pub use remu_state_mujoco::{
    MOTION_BLOCKED, MOTION_MAX_POINTS, MOTION_PENDING, MOTION_REACHED, MOTION_RUNNING,
    MOTION_UNREACHABLE,
};

/// A command snapshot, matching the embedded HAL's layout.
#[derive(Clone, Copy, Default)]
pub struct MotionPath {
    pub seq: u32,
    pub count: usize,
    pub points: [[f32; 3]; MOTION_MAX_POINTS],
}

static HOST: OnceLock<Arc<MotionHost>> = OnceLock::new();

pub(crate) fn host() -> &'static Arc<MotionHost> {
    HOST.get_or_init(|| Arc::new(MotionHost::new()))
}

pub fn read_motion() -> MotionPath {
    let command = host().command();
    let count = command.points.len().min(MOTION_MAX_POINTS);
    let mut points = [[0.0; 3]; MOTION_MAX_POINTS];
    for (dst, src) in points.iter_mut().zip(command.points.iter()) {
        *dst = [src[0] as f32, src[1] as f32, src[2] as f32];
    }
    MotionPath {
        seq: command.seq,
        count,
        points,
    }
}

pub fn write_motion_status(status: u32) {
    host().set_status(status);
}

pub fn write_motion_ack(seq: u32) {
    host().ack(seq);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_mailbox_roundtrips() {
        let seq = host().publish(vec![[0.1, 0.2, 0.3], [0.4, 0.5, 0.6]]);
        let path = read_motion();
        assert_eq!(path.seq, seq);
        assert_eq!(path.count, 2);
        assert_eq!(path.points[0], [0.1, 0.2, 0.3]);
        assert_eq!(path.points[1], [0.4, 0.5, 0.6]);

        write_motion_ack(seq);
        write_motion_status(MOTION_RUNNING);
        assert_eq!(host().ack_seq(), seq);
        assert_eq!(host().status(), MOTION_RUNNING);
        host().publish(Vec::new());
    }
}
