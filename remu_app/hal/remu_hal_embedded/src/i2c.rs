//! Polling I2C master: byte-level START/ADDR/DATA/ACK/STOP registers.
//!
//! The bus and its targets are simulated by remu; this driver only programs the
//! controller at `I2C_BASE`. No interrupts: software polls `STATUS`.

use crate::addresses::I2C_BASE;

const REG_CTRL: usize = 0x00;
const REG_STATUS: usize = 0x04;
const REG_ADDR: usize = 0x08;
const REG_DATA: usize = 0x0C;

const CTRL_START: u32 = 1 << 0;
const CTRL_STOP: u32 = 1 << 1;
const CTRL_READ: u32 = 1 << 2;
const CTRL_ACK: u32 = 1 << 3;
const CTRL_NACK: u32 = 1 << 4;

const STATUS_ACK: u32 = 1 << 1;

/// Whether this platform has an I2C controller.
pub const SUPPORTED: bool = true;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum I2cError {
    /// The addressed target did not acknowledge.
    Nack,
    /// This platform has no I2C controller.
    Unsupported,
}

pub struct I2c {
    base: usize,
}

impl Default for I2c {
    fn default() -> Self {
        Self::new()
    }
}

impl I2c {
    pub const fn new() -> Self {
        Self { base: I2C_BASE }
    }

    #[inline]
    fn read_reg(&self, offset: usize) -> u32 {
        unsafe { core::ptr::read_volatile((self.base + offset) as *const u32) }
    }

    #[inline]
    fn write_reg(&self, offset: usize, value: u32) {
        unsafe { core::ptr::write_volatile((self.base + offset) as *mut u32, value) }
    }

    #[inline]
    fn fence() {
        unsafe { core::arch::asm!("fence iorw, iorw", options(nostack, preserves_flags)) };
    }

    fn status(&self) -> u32 {
        self.read_reg(REG_STATUS)
    }

    fn start(&mut self, addr: u8, read: bool) -> Result<(), I2cError> {
        self.write_reg(REG_ADDR, u32::from(addr));
        let ctrl = CTRL_START | if read { CTRL_READ } else { 0 };
        self.write_reg(REG_CTRL, ctrl);
        Self::fence();
        if self.status() & STATUS_ACK == 0 {
            self.write_reg(REG_CTRL, CTRL_STOP);
            return Err(I2cError::Nack);
        }
        Ok(())
    }

    fn stop(&mut self) {
        self.write_reg(REG_CTRL, CTRL_STOP);
        Self::fence();
    }

    fn write_byte(&mut self, byte: u8) -> Result<(), I2cError> {
        self.write_reg(REG_DATA, u32::from(byte));
        Self::fence();
        if self.status() & STATUS_ACK == 0 {
            Err(I2cError::Nack)
        } else {
            Ok(())
        }
    }

    fn read_byte(&mut self, ack: bool) -> u8 {
        let byte = self.read_reg(REG_DATA) as u8;
        self.write_reg(REG_CTRL, if ack { CTRL_ACK } else { CTRL_NACK });
        Self::fence();
        byte
    }

    /// Write `bytes` to `addr` and issue STOP.
    pub fn write(&mut self, addr: u8, bytes: &[u8]) -> Result<(), I2cError> {
        self.start(addr, false)?;
        for &byte in bytes {
            if let Err(error) = self.write_byte(byte) {
                self.stop();
                return Err(error);
            }
        }
        self.stop();
        Ok(())
    }

    /// Read `buf.len()` bytes from `addr` and issue STOP.
    pub fn read(&mut self, addr: u8, buf: &mut [u8]) -> Result<(), I2cError> {
        self.start(addr, true)?;
        let last = buf.len().saturating_sub(1);
        for (i, byte) in buf.iter_mut().enumerate() {
            *byte = self.read_byte(i != last);
        }
        self.stop();
        Ok(())
    }

    /// Write `wr`, repeated START, then read `rd.len()` bytes from `addr`.
    pub fn write_read(&mut self, addr: u8, wr: &[u8], rd: &mut [u8]) -> Result<(), I2cError> {
        self.start(addr, false)?;
        for &byte in wr {
            if let Err(error) = self.write_byte(byte) {
                self.stop();
                return Err(error);
            }
        }
        self.start(addr, true)?;
        let last = rd.len().saturating_sub(1);
        for (i, byte) in rd.iter_mut().enumerate() {
            *byte = self.read_byte(i != last);
        }
        self.stop();
        Ok(())
    }
}
