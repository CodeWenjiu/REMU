//! Recorded reference: `lerobot/nyu_franka_play_dataset` (MIT), episode 141,
//! 5 fps, 277 samples (55.2 s), columns 0..12 of `observation.state`:
//! seven joint angles, the grasp-point position (m), then roll/pitch/yaw (rad)
//! of the flange frame. The dataset's `action` is the forward difference of
//! this same state, as in the project's `get_actions`.
//!
//! Payload: little-endian `f32`, 13 per sample.

const BYTES: &[u8] = include_bytes!("traj.bin");

pub(crate) const SAMPLES: usize = 277;
pub(crate) const SOURCE_HZ: f32 = 5.0;
pub(crate) const JOINTS: usize = 7;
pub(crate) const STATE: usize = 13;

pub(crate) fn sample(index: usize) -> [f32; STATE] {
    let mut s = [0.0f32; STATE];
    for (i, value) in s.iter_mut().enumerate() {
        let at = index * STATE * 4 + i * 4;
        *value = f32::from_le_bytes([BYTES[at], BYTES[at + 1], BYTES[at + 2], BYTES[at + 3]]);
    }
    s
}
