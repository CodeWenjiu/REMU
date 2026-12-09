//! Cross-node mailbox: a 32-bit word FIFO behind one MMIO window on every
//! node. All nodes share the same [`MailboxHost`], so a word written to TX on
//! one node is read from RX on another.
//!
//! RX-ready raises `MEIP` while the FIFO is non-empty, so the line is level
//! sensitive: a handler must drain RX before returning.

use std::backtrace::Backtrace;
use std::sync::Arc;

use crate::bus::BusError;

use super::{DeviceContext, MailboxHost};

pub(super) const REG_STATUS: usize = 0x00;
pub(super) const REG_TX: usize = 0x04;
pub(super) const REG_RX: usize = 0x08;
pub(super) const MAILBOX_SIZE: usize = 0x0c;

pub(super) const STATUS_RX_READY: u32 = 1 << 0;
pub(super) const STATUS_TX_EMPTY: u32 = 1 << 1;

pub(crate) struct Mailbox {
    host: Option<Arc<MailboxHost>>,
}

impl Mailbox {
    pub(crate) fn new() -> Self {
        Self { host: None }
    }

    fn host(&self) -> &Arc<MailboxHost> {
        self.host.as_ref().expect("mailbox host not initialized")
    }
}

impl crate::bus::device::DeviceAccess for Mailbox {
    fn name(&self) -> &str {
        "mailbox"
    }

    fn size(&self) -> usize {
        MAILBOX_SIZE
    }

    fn attach_context(&mut self, ctx: &DeviceContext) {
        self.host = Some(Arc::clone(ctx.mailbox()));
    }

    fn irq_pending(&self) -> u32 {
        if self.host().is_empty() {
            0
        } else {
            remu_isa::isa::reg::irq::MEIP
        }
    }

    fn read_32(&mut self, offset: usize) -> Result<u32, BusError> {
        match offset {
            REG_STATUS => {
                let rx = if self.host().is_empty() {
                    0
                } else {
                    STATUS_RX_READY
                };
                Ok(rx | STATUS_TX_EMPTY)
            }
            REG_RX => Ok(self.host().pop().unwrap_or(0)),
            _ => Err(BusError::UnsupportedAccessWidth(
                32,
                Backtrace::capture(),
            )),
        }
    }

    fn write_32(&mut self, offset: usize, value: u32) -> Result<(), BusError> {
        match offset {
            REG_TX => {
                self.host().push(value);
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

    fn device(host: Arc<MailboxHost>) -> Mailbox {
        Mailbox { host: Some(host) }
    }

    #[test]
    fn rx_ready_raises_meip_until_drained() {
        let host = Arc::new(MailboxHost::new());
        let mut receiver = device(Arc::clone(&host));

        assert_eq!(receiver.irq_pending(), 0);
        host.push(0x1234);
        assert_eq!(receiver.irq_pending(), remu_isa::isa::reg::irq::MEIP);

        assert_eq!(receiver.read_32(REG_RX).unwrap(), 0x1234);
        assert_eq!(receiver.irq_pending(), 0);
    }

    #[test]
    fn words_cross_between_devices_sharing_a_host() {
        let host = Arc::new(MailboxHost::new());
        let mut sender = device(Arc::clone(&host));
        let mut receiver = device(host);

        assert_eq!(sender.read_32(REG_STATUS).unwrap(), STATUS_TX_EMPTY);
        assert_eq!(receiver.read_32(REG_RX).unwrap(), 0);
        sender.write_32(REG_TX, 0x1111_1111).unwrap();
        sender.write_32(REG_TX, 0x2222_2222).unwrap();

        assert_eq!(
            receiver.read_32(REG_STATUS).unwrap(),
            STATUS_TX_EMPTY | STATUS_RX_READY
        );
        assert_eq!(receiver.read_32(REG_RX).unwrap(), 0x1111_1111);
        assert_eq!(receiver.read_32(REG_RX).unwrap(), 0x2222_2222);
        assert_eq!(receiver.read_32(REG_STATUS).unwrap(), STATUS_TX_EMPTY);
    }
}
