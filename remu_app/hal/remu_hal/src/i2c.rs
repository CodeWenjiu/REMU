//! Polling I2C master.
//!
//! Only bare-metal RISC-V has the controller; the other arms report
//! [`SUPPORTED`] = `false` and return [`I2cError::Unsupported`].

#[cfg(target_os = "none")]
pub use remu_hal_embedded::i2c::{I2c, I2cError, SUPPORTED};

#[cfg(not(target_os = "none"))]
pub const SUPPORTED: bool = false;

#[cfg(not(target_os = "none"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum I2cError {
    /// The addressed target did not acknowledge.
    Nack,
    /// This platform has no I2C controller.
    Unsupported,
}

#[cfg(not(target_os = "none"))]
pub struct I2c;

#[cfg(not(target_os = "none"))]
impl Default for I2c {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(not(target_os = "none"))]
impl I2c {
    pub const fn new() -> Self {
        Self
    }

    pub fn write(&mut self, _addr: u8, _bytes: &[u8]) -> Result<(), I2cError> {
        Err(I2cError::Unsupported)
    }

    pub fn read(&mut self, _addr: u8, _buf: &mut [u8]) -> Result<(), I2cError> {
        Err(I2cError::Unsupported)
    }

    pub fn write_read(
        &mut self,
        _addr: u8,
        _wr: &[u8],
        _rd: &mut [u8],
    ) -> Result<(), I2cError> {
        Err(I2cError::Unsupported)
    }
}
