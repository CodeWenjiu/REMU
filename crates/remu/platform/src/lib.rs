//! Default physical address map shared by firmware, simulators and RTL.

#![no_std]

pub const RAM_BASE: u64 = 0x8000_0000;
pub const RAM_SIZE: u64 = 128 * 1024 * 1024;
pub const RAM_END: u64 = RAM_BASE + RAM_SIZE;
pub const APP_ARGS_MAX: usize = 4096;
pub const APP_ARGS_BASE: usize = RAM_END as usize - APP_ARGS_MAX;

pub const FINISHER_BASE: u64 = 0x0010_0000;
pub const FINISHER_SIZE: u64 = 4;
pub const BENCH_TIMER_BASE: u64 = 0x0020_0000;
pub const BENCH_TIMER_SIZE: u64 = 0x20;

pub const TIME_HZ: u32 = 10_000_000;
pub const CLINT_BASE: u64 = 0x0200_0000;
pub const CLINT_SIZE: u64 = 0xc000;
pub const MTIMECMP_OFF: usize = 0x4000;
pub const MTIME_OFF: usize = 0xbff8;

pub const UART_BASE: u64 = 0x1000_0000;
pub const UART_SIZE: u64 = 8;
pub const MAILBOX_BASE: u64 = 0x1000_2000;
pub const I2C_BASE: u64 = 0x1000_3000;

pub const DISPLAY_BASE: u64 = 0x8800_0000;
pub const MOUSE_BASE: u64 = DISPLAY_BASE + 0x1000;
pub const KEYBOARD_BASE: u64 = DISPLAY_BASE + 0x2000;
pub const FB_BASE: u64 = 0x8900_0000;
pub const FB_WIDTH: usize = 2048;
pub const FB_HEIGHT: usize = 2048;
pub const ARM_BASE: u64 = 0x8a00_0000;
pub const ARM_SIZE: u64 = (arm::REG_QPOS_10 + size_of::<u32>()) as u64;
pub const SCAN_BASE: u64 = 0x8b00_0000;
pub const MOTION_BASE: u64 = 0x8c00_0000;

pub mod arm {
    pub const MAX_TARGETS: usize = 8;
    pub const MAX_QPOS: usize = 11;

    pub const REG_NU: usize = 0x00;
    pub const REG_NQ: usize = 0x04;
    pub const REG_TARGET: usize = 0x08;
    pub const REG_COMMIT: usize = 0x28;
    pub const REG_STEPS: usize = 0x2c;
    pub const REG_QPOS: usize = 0x30;
    pub const REG_TIME: usize = 0x58;
    pub const REG_COMMITS: usize = 0x5c;
    pub const REG_STATUS: usize = 0x60;
    pub const REG_TIMESTEP: usize = 0x64;
    /// Joint 10 follows the status registers to preserve the original offsets.
    pub const REG_QPOS_10: usize = 0x68;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_regions_fit_the_rv32_address_space() {
        assert_eq!(APP_ARGS_BASE, 0x87ff_f000);
        assert_eq!(APP_ARGS_BASE + APP_ARGS_MAX, RAM_END as usize);
        let fb_size = (FB_WIDTH * FB_HEIGHT * size_of::<u32>()) as u64;
        for (base, size, next) in [
            (RAM_BASE, RAM_SIZE, DISPLAY_BASE),
            (FB_BASE, fb_size, ARM_BASE),
        ] {
            assert!(base + size <= next);
            assert!(u32::try_from(base + size - 1).is_ok());
        }
    }

    #[test]
    fn clint_registers_are_aligned_and_inside_the_window() {
        for offset in [MTIMECMP_OFF, MTIME_OFF] {
            assert_eq!(offset % size_of::<u64>(), 0);
            assert!((offset + size_of::<u64>()) as u64 <= CLINT_SIZE);
        }
    }
}
