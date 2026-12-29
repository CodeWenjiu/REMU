//! CLINT (Core Local Interruptor) device — standard RISC-V layout.
//!
//! Layout (single hart):
//! - 0x0000: msip (4 bytes, bit 0)
//! - 0x4000: mtimecmp (8 bytes)
//! - 0xBFF8: mtime (8 bytes, read-only; value = elapsed host time at 10 MHz)
//!
//! The device keeps no notion of "now": `mtime` is a pure function of the host
//! clock, and the comparator line is evaluated whenever the CPU asks
//! ([`DeviceAccess::irq_pending`]), at whatever cadence the CPU chose.

use std::time::Instant;

use remu_isa::isa::reg::irq;
use remu_platform::{MTIME_OFF, MTIMECMP_OFF, TIME_HZ};

use crate::bus::{BusError, device::DeviceAccess};

const MTIME_HIGH_OFF: usize = MTIME_OFF + 4;
const MTIMECMP_HIGH_OFF: usize = MTIMECMP_OFF + 4;
/// msip register offset for hart 0 (32-bit).
const MSIP_OFF: usize = 0x0000;

fn mtime_ticks_from_elapsed_nanos(nanos: u128) -> u64 {
    (nanos * u128::from(TIME_HZ) / 1_000_000_000) as u64
}

pub(super) struct Clint {
    base_instant: Instant,
    mtimecmp: u64,
    msip: u32,
}

impl Clint {
    pub(super) fn new() -> Self {
        Self {
            base_instant: Instant::now(),
            // Nothing is due until software asks for a deadline. Zero would
            // leave MTIP asserted from reset.
            mtimecmp: u64::MAX,
            msip: 0,
        }
    }

    fn mtime_now(&self) -> u64 {
        mtime_ticks_from_elapsed_nanos(self.base_instant.elapsed().as_nanos())
    }
}

impl Default for Clint {
    fn default() -> Self {
        Self::new()
    }
}

impl DeviceAccess for Clint {
    fn name(&self) -> &str {
        "clint"
    }

    fn size(&self) -> usize {
        remu_platform::CLINT_SIZE as usize
    }

    fn access_width(&self) -> usize {
        64
    }

    fn irq_pending(&self) -> u32 {
        let mut bits = 0;
        if self.msip & 1 != 0 {
            bits |= irq::MSIP;
        }
        if self.mtime_now() >= self.mtimecmp {
            bits |= irq::MTIP;
        }
        bits
    }

    fn read_32(&mut self, offset: usize) -> Result<u32, BusError> {
        Ok(match offset {
            MSIP_OFF => self.msip,
            MTIMECMP_OFF => self.mtimecmp as u32,
            MTIMECMP_HIGH_OFF => (self.mtimecmp >> 32) as u32,
            MTIME_OFF => self.mtime_now() as u32,
            MTIME_HIGH_OFF => (self.mtime_now() >> 32) as u32,
            _ => 0,
        })
    }

    fn write_32(&mut self, offset: usize, value: u32) -> Result<(), BusError> {
        match offset {
            MSIP_OFF => self.msip = value & 1,
            // RV32 firmware programs the 64-bit comparator in two stores.
            MTIMECMP_OFF => self.mtimecmp = (self.mtimecmp & !0xFFFF_FFFF) | u64::from(value),
            MTIMECMP_HIGH_OFF => {
                self.mtimecmp = (self.mtimecmp & 0xFFFF_FFFF) | (u64::from(value) << 32);
            }
            _ => {}
        }
        Ok(())
    }

    fn read_64(&mut self, offset: usize) -> Result<u64, BusError> {
        Ok(match offset {
            MTIMECMP_OFF => self.mtimecmp,
            MTIME_OFF => self.mtime_now(),
            _ => 0,
        })
    }

    fn write_64(&mut self, offset: usize, value: u64) -> Result<(), BusError> {
        if offset == MTIMECMP_OFF {
            self.mtimecmp = value;
        }
        // MTIME_OFF is read-only: host time is the only source.
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mtime_tracks_the_platform_timebase() {
        assert_eq!(
            mtime_ticks_from_elapsed_nanos(1_000_000_000),
            u64::from(TIME_HZ)
        );
        assert_eq!(mtime_ticks_from_elapsed_nanos(99), 0);
        assert_eq!(mtime_ticks_from_elapsed_nanos(100), 1);
    }

    #[test]
    fn no_timer_interrupt_at_reset() {
        assert_eq!(Clint::new().irq_pending(), 0);
    }

    #[test]
    fn a_past_deadline_raises_mtip() {
        let mut clint = Clint::new();
        clint.write_64(MTIMECMP_OFF, 0).unwrap();
        assert_eq!(clint.irq_pending() & irq::MTIP, irq::MTIP);

        clint.write_64(MTIMECMP_OFF, u64::MAX).unwrap();
        assert_eq!(clint.irq_pending() & irq::MTIP, 0, "the line drops again");
    }

    #[test]
    fn rv32_programs_the_comparator_in_two_stores() {
        let mut clint = Clint::new();
        clint.write_32(MTIMECMP_OFF, 0).unwrap();
        clint.write_32(MTIMECMP_HIGH_OFF, 0).unwrap();

        assert_eq!(clint.read_64(MTIMECMP_OFF).unwrap(), 0);
        assert_eq!(clint.irq_pending() & irq::MTIP, irq::MTIP);
    }

    #[test]
    fn msip_keeps_only_bit_zero() {
        let mut clint = Clint::new();
        clint.write_32(MSIP_OFF, 0xFFFF_FFFF).unwrap();

        assert_eq!(clint.read_32(MSIP_OFF).unwrap(), 1);
        assert_eq!(clint.irq_pending() & irq::MSIP, irq::MSIP);
    }
}
