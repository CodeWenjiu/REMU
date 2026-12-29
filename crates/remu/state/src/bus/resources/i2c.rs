//! Shared I2C bus: one master controller per node, addressable targets behind
//! one host. Targets are plain Rust models; no RTL or pin-level access.

use std::collections::HashMap;
use std::sync::Mutex;

/// A target on the bus, addressed by its 7-bit I2C address.
pub(crate) trait I2cTarget: Send {
    /// START + address phase. Returns true when the target ACKs.
    fn start(&mut self, read: bool) -> bool;
    /// One master-to-target byte. Returns true when the target ACKs.
    fn write(&mut self, byte: u8) -> bool;
    /// One target-to-master byte.
    fn read(&mut self) -> u8;
    /// Master ACK (true) or NACK (false) after a read byte.
    fn ack(&mut self, ack: bool);
    /// STOP condition.
    fn stop(&mut self);
}

struct Bus {
    targets: HashMap<u8, Box<dyn I2cTarget>>,
    owner: Option<u64>,
    active: Option<u8>,
}

impl Bus {
    fn target(&mut self, addr: u8) -> Option<&mut (dyn I2cTarget + 'static)> {
        self.targets.get_mut(&addr).map(Box::as_mut)
    }
}

/// One I2C bus shared by every node of a system. A transaction owns the bus
/// from START to STOP; another master's START is NACKed until it ends.
pub struct I2cHost {
    bus: Mutex<Bus>,
}

impl Default for I2cHost {
    fn default() -> Self {
        Self::new()
    }
}

impl I2cHost {
    pub fn new() -> Self {
        let mut targets: HashMap<u8, Box<dyn I2cTarget>> = HashMap::new();
        targets.insert(0x48, Box::new(RegisterTarget::new()));
        Self {
            bus: Mutex::new(Bus {
                targets,
                owner: None,
                active: None,
            }),
        }
    }

    pub(crate) fn start(&self, owner: u64, addr: u8, read: bool) -> bool {
        let mut bus = self.bus.lock().expect("i2c host poisoned");
        if bus.owner.is_some_and(|active| active != owner) {
            return false;
        }
        let ack = bus
            .targets
            .get_mut(&addr)
            .is_some_and(|target| target.start(read));
        if ack {
            bus.owner = Some(owner);
            bus.active = Some(addr);
        }
        ack
    }

    pub(crate) fn write(&self, owner: u64, byte: u8) -> bool {
        let mut bus = self.bus.lock().expect("i2c host poisoned");
        if bus.owner != Some(owner) {
            return false;
        }
        let Some(addr) = bus.active else {
            return false;
        };
        bus.target(addr)
            .is_some_and(|target| target.write(byte))
    }

    pub(crate) fn read(&self, owner: u64) -> u8 {
        let mut bus = self.bus.lock().expect("i2c host poisoned");
        if bus.owner != Some(owner) {
            return 0;
        }
        let Some(addr) = bus.active else {
            return 0;
        };
        bus.target(addr).map_or(0, |target| target.read())
    }

    pub(crate) fn ack(&self, owner: u64, ack: bool) {
        let mut bus = self.bus.lock().expect("i2c host poisoned");
        if bus.owner != Some(owner) {
            return;
        }
        let Some(addr) = bus.active else {
            return;
        };
        if let Some(target) = bus.target(addr) {
            target.ack(ack);
        }
    }

    pub(crate) fn stop(&self, owner: u64) {
        let mut bus = self.bus.lock().expect("i2c host poisoned");
        if bus.owner != Some(owner) {
            return;
        }
        if let Some(addr) = bus.active
            && let Some(target) = bus.target(addr)
        {
            target.stop();
        }
        bus.owner = None;
        bus.active = None;
    }
}

/// A 256-byte register file: the first write byte sets the register pointer,
/// later bytes (or reads) advance it.
struct RegisterTarget {
    regs: [u8; 256],
    ptr: u8,
    first_write: bool,
}

impl RegisterTarget {
    fn new() -> Self {
        let mut regs = [0; 256];
        regs[0x00] = 0x5A;
        Self {
            regs,
            ptr: 0,
            first_write: true,
        }
    }
}

impl I2cTarget for RegisterTarget {
    fn start(&mut self, read: bool) -> bool {
        self.first_write = !read;
        true
    }

    fn write(&mut self, byte: u8) -> bool {
        if self.first_write {
            self.ptr = byte;
            self.first_write = false;
        } else {
            self.regs[self.ptr as usize] = byte;
            self.ptr = self.ptr.wrapping_add(1);
        }
        true
    }

    fn read(&mut self) -> u8 {
        let byte = self.regs[self.ptr as usize];
        self.ptr = self.ptr.wrapping_add(1);
        byte
    }

    fn ack(&mut self, _ack: bool) {}

    fn stop(&mut self) {
        self.first_write = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_target_roundtrips() {
        let host = I2cHost::new();
        let owner = 1;

        assert!(host.start(owner, 0x48, false));
        assert!(host.write(owner, 0x10));
        assert!(host.write(owner, 0xDE));
        assert!(host.write(owner, 0xAD));
        host.stop(owner);

        assert!(host.start(owner, 0x48, false));
        assert!(host.write(owner, 0x10));
        host.stop(owner);

        assert!(host.start(owner, 0x48, true));
        assert_eq!(host.read(owner), 0xDE);
        assert_eq!(host.read(owner), 0xAD);
        host.stop(owner);
    }

    #[test]
    fn missing_target_nacks() {
        let host = I2cHost::new();
        assert!(!host.start(1, 0x7F, false));
        assert!(!host.write(1, 0));
    }

    #[test]
    fn second_master_nacks_until_stop() {
        let host = I2cHost::new();
        assert!(host.start(1, 0x48, false));
        assert!(!host.start(2, 0x48, false));
        host.stop(1);
        assert!(host.start(2, 0x48, false));
        host.stop(2);
    }
}
