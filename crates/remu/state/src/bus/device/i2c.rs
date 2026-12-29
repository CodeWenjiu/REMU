//! I2C master controller: byte-level START/ADDR/DATA/ACK/STOP registers.
//!
//! The bus itself is a system resource; every node's controller talks to the
//! same addressable targets. No interrupts yet: software polls `STATUS`.

use std::backtrace::Backtrace;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::bus::BusError;

use super::{DeviceContext, I2cHost};

const REG_CTRL: usize = 0x00;
const REG_STATUS: usize = 0x04;
const REG_ADDR: usize = 0x08;
const REG_DATA: usize = 0x0c;
const I2C_SIZE: usize = 0x10;

const CTRL_START: u32 = 1 << 0;
const CTRL_STOP: u32 = 1 << 1;
const CTRL_READ: u32 = 1 << 2;
const CTRL_ACK: u32 = 1 << 3;
const CTRL_NACK: u32 = 1 << 4;

const STATUS_BUSY: u32 = 1 << 0;
const STATUS_ACK: u32 = 1 << 1;
const STATUS_RX_READY: u32 = 1 << 2;

static NEXT_OWNER: AtomicU64 = AtomicU64::new(1);

pub(crate) struct I2c {
    owner: u64,
    host: Option<Arc<I2cHost>>,
    addr: u8,
    busy: bool,
    ack: bool,
    read: bool,
}

impl I2c {
    pub(crate) fn new() -> Self {
        Self {
            owner: NEXT_OWNER.fetch_add(1, Ordering::Relaxed),
            host: None,
            addr: 0,
            busy: false,
            ack: false,
            read: false,
        }
    }

    fn host(&self) -> &I2cHost {
        self.host.as_deref().expect("i2c host not initialized")
    }
}

impl crate::bus::device::DeviceAccess for I2c {
    fn name(&self) -> &str {
        "i2c"
    }

    fn size(&self) -> usize {
        I2C_SIZE
    }

    fn attach_context(&mut self, ctx: &DeviceContext) {
        self.host = Some(Arc::clone(ctx.i2c()));
    }

    fn read_32(&mut self, offset: usize) -> Result<u32, BusError> {
        match offset {
            REG_STATUS => {
                let mut status = 0;
                if self.busy {
                    status |= STATUS_BUSY;
                }
                if self.ack {
                    status |= STATUS_ACK;
                }
                if self.busy && self.read {
                    status |= STATUS_RX_READY;
                }
                Ok(status)
            }
            REG_DATA => Ok(u32::from(if self.read {
                self.host().read(self.owner)
            } else {
                0
            })),
            _ => Err(BusError::UnsupportedAccessWidth(
                32,
                Backtrace::capture(),
            )),
        }
    }

    fn write_32(&mut self, offset: usize, value: u32) -> Result<(), BusError> {
        match offset {
            REG_CTRL => {
                if value & CTRL_START != 0 {
                    self.busy = true;
                    self.read = value & CTRL_READ != 0;
                    self.ack = self.host().start(self.owner, self.addr, self.read);
                }
                if value & CTRL_ACK != 0 {
                    self.host().ack(self.owner, true);
                }
                if value & CTRL_NACK != 0 {
                    self.host().ack(self.owner, false);
                }
                if value & CTRL_STOP != 0 {
                    self.host().stop(self.owner);
                    self.busy = false;
                    self.read = false;
                }
                Ok(())
            }
            REG_ADDR => {
                self.addr = (value & 0x7F) as u8;
                Ok(())
            }
            REG_DATA => {
                self.ack = self.host().write(self.owner, value as u8);
                Ok(())
            }
            _ => Err(BusError::UnsupportedAccessWidth(
                32,
                Backtrace::capture(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::device::DeviceAccess as _;

    fn device() -> I2c {
        let mut dev = I2c::new();
        dev.host = Some(Arc::new(I2cHost::new()));
        dev
    }

    #[test]
    fn write_then_read_roundtrips() {
        let mut dev = device();
        dev.write_32(REG_ADDR, 0x48).unwrap();
        dev.write_32(REG_CTRL, CTRL_START).unwrap();
        assert_ne!(dev.read_32(REG_STATUS).unwrap() & STATUS_ACK, 0);
        dev.write_32(REG_DATA, 0x10).unwrap();
        dev.write_32(REG_DATA, 0xDE).unwrap();
        dev.write_32(REG_DATA, 0xAD).unwrap();
        dev.write_32(REG_CTRL, CTRL_STOP).unwrap();

        dev.write_32(REG_CTRL, CTRL_START).unwrap();
        dev.write_32(REG_DATA, 0x10).unwrap();
        dev.write_32(REG_CTRL, CTRL_STOP).unwrap();

        dev.write_32(REG_CTRL, CTRL_START | CTRL_READ).unwrap();
        assert_eq!(dev.read_32(REG_DATA).unwrap(), 0xDE);
        assert_eq!(dev.read_32(REG_DATA).unwrap(), 0xAD);
        dev.write_32(REG_CTRL, CTRL_NACK).unwrap();
        dev.write_32(REG_CTRL, CTRL_STOP).unwrap();
    }

    #[test]
    fn missing_target_nacks() {
        let mut dev = device();
        dev.write_32(REG_ADDR, 0x7F).unwrap();
        dev.write_32(REG_CTRL, CTRL_START).unwrap();
        assert_eq!(dev.read_32(REG_STATUS).unwrap() & STATUS_ACK, 0);
    }
}
