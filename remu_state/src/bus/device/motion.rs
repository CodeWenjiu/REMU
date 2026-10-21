//! Motion task device: the MCU-facing register window over the arm view's
//! command mailbox. The host writes a path; the device latches it on SEQ and
//! exposes points/status to the app.

use std::backtrace::Backtrace;
use std::sync::Arc;

use remu_state_mujoco::{MOTION_MAX_POINTS, MotionCommand, MotionHost};

use crate::bus::{BusError, device::DeviceContext};

pub(super) const REG_SEQ: usize = 0x00;
pub(super) const REG_COUNT: usize = 0x04;
pub(super) const REG_STATUS: usize = 0x08;
pub(super) const REG_ACK_SEQ: usize = 0x0c;
pub(super) const REG_POINTS: usize = 0x10;
pub(super) const MOTION_REG_SIZE: usize = REG_POINTS + 3 * 4 * MOTION_MAX_POINTS;

pub(super) struct Motion {
    host: Option<Arc<MotionHost>>,
    latched: MotionCommand,
}

impl Motion {
    pub(super) fn new() -> Self {
        Self {
            host: None,
            latched: MotionCommand::default(),
        }
    }

    fn host(&self) -> &Arc<MotionHost> {
        self.host.as_ref().expect("motion host not initialized")
    }
}

impl super::DeviceAccess for Motion {
    fn name(&self) -> &str {
        "motion"
    }

    fn size(&self) -> usize {
        MOTION_REG_SIZE
    }

    fn attach_context(&mut self, ctx: &DeviceContext) {
        self.host = Some(Arc::clone(ctx.motion()));
    }

    fn read_32(&mut self, offset: usize) -> Result<u32, BusError> {
        match offset {
            REG_SEQ => {
                let command = self.host().command();
                if command.seq != self.latched.seq {
                    self.latched = command.clone();
                }
                Ok(self.latched.seq)
            }
            REG_COUNT => Ok(self.latched.points.len() as u32),
            REG_STATUS => Ok(self.host().status()),
            offset if offset >= REG_POINTS && (offset - REG_POINTS).is_multiple_of(4) => {
                let word = (offset - REG_POINTS) / 4;
                let point = word / 3;
                let component = word % 3;
                let value = self
                    .latched
                    .points
                    .get(point)
                    .map_or(0.0, |p| p[component] as f32);
                Ok(value.to_bits())
            }
            _ => Err(BusError::UnsupportedAccessWidth(
                32,
                Backtrace::capture(),
            )),
        }
    }

    fn write_32(&mut self, offset: usize, value: u32) -> Result<(), BusError> {
        match offset {
            REG_STATUS => self.host().set_status(value),
            REG_ACK_SEQ => self.host().ack(value),
            _ => {
                return Err(BusError::UnsupportedAccessWidth(
                    32,
                    Backtrace::capture(),
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::device::DeviceAccess as _;
    use remu_state_mujoco::MOTION_RUNNING;

    fn ctx() -> DeviceContext {
        let mut ctx = DeviceContext::default();
        ctx.set_motion(Arc::new(MotionHost::new()));
        ctx
    }

    fn device(ctx: &DeviceContext) -> Motion {
        let mut dev = Motion::new();
        dev.attach_context(ctx);
        dev
    }

    #[test]
    fn seq_latches_a_consistent_command_snapshot() {
        let ctx = ctx();
        let host = Arc::clone(ctx.motion());
        let mut dev = device(&ctx);
        assert_eq!(dev.read_32(REG_SEQ).unwrap(), 0);
        assert_eq!(dev.read_32(REG_COUNT).unwrap(), 0);

        host.publish(vec![[1.25, -2.5, 3.75], [4.0, 5.0, 6.0]]);
        // Not latched until the app reads SEQ.
        assert_eq!(dev.read_32(REG_COUNT).unwrap(), 0);
        assert_eq!(dev.read_32(REG_SEQ).unwrap(), 1);
        assert_eq!(dev.read_32(REG_COUNT).unwrap(), 2);
        assert_eq!(f32::from_bits(dev.read_32(REG_POINTS).unwrap()), 1.25);
        assert_eq!(f32::from_bits(dev.read_32(REG_POINTS + 4).unwrap()), -2.5);
        assert_eq!(f32::from_bits(dev.read_32(REG_POINTS + 8).unwrap()), 3.75);
        assert_eq!(f32::from_bits(dev.read_32(REG_POINTS + 12).unwrap()), 4.0);
    }

    #[test]
    fn status_and_ack_are_written_back_to_the_host() {
        let ctx = ctx();
        let host = Arc::clone(ctx.motion());
        let mut dev = device(&ctx);
        dev.write_32(REG_ACK_SEQ, 7).unwrap();
        dev.write_32(REG_STATUS, MOTION_RUNNING).unwrap();
        assert_eq!(host.ack_seq(), 7);
        assert_eq!(host.status(), MOTION_RUNNING);
        assert_eq!(dev.read_32(REG_STATUS).unwrap(), MOTION_RUNNING);
    }
}
