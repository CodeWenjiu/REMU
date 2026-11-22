//! CLINT `mtime` — wall-clock style tick counter — and the hart timer comparator.

pub(crate) const CLINT_BASE: usize = 0x0200_0000;
pub(crate) const MTIMECMP_OFF: usize = 0x4000;
pub(crate) const MTIME_LO_OFF: usize = 0xBFF8;
pub const MTIME_TICK_HZ: u64 = 10_000_000;

/// Read 64-bit CLINT `mtime` (RV32-safe: high/low/high until consistent).
#[inline]
pub fn read_mtime() -> u64 {
    #[cfg(target_arch = "riscv64")]
    unsafe {
        core::ptr::read_volatile((CLINT_BASE + MTIME_LO_OFF) as *const u64)
    }
    #[cfg(target_arch = "riscv32")]
    loop {
        let hi1 =
            unsafe { core::ptr::read_volatile((CLINT_BASE + MTIME_LO_OFF + 4) as *const u32) };
        let lo = unsafe { core::ptr::read_volatile((CLINT_BASE + MTIME_LO_OFF) as *const u32) };
        let hi2 =
            unsafe { core::ptr::read_volatile((CLINT_BASE + MTIME_LO_OFF + 4) as *const u32) };
        if hi1 == hi2 {
            return ((hi1 as u64) << 32) | (lo as u64);
        }
    }
    // Fallback for bare-metal arches other than riscv32/riscv64 (this HAL
    // models those two device families only).
    #[cfg(not(any(target_arch = "riscv32", target_arch = "riscv64")))]
    {
        0
    }
}

/// Read the hart-0 `mtimecmp` deadline (RV32-safe: high/low/high until consistent).
#[inline]
pub fn mtimecmp() -> u64 {
    #[cfg(target_arch = "riscv64")]
    unsafe {
        core::ptr::read_volatile((CLINT_BASE + MTIMECMP_OFF) as *const u64)
    }
    #[cfg(target_arch = "riscv32")]
    loop {
        let hi1 =
            unsafe { core::ptr::read_volatile((CLINT_BASE + MTIMECMP_OFF + 4) as *const u32) };
        let lo = unsafe { core::ptr::read_volatile((CLINT_BASE + MTIMECMP_OFF) as *const u32) };
        let hi2 =
            unsafe { core::ptr::read_volatile((CLINT_BASE + MTIMECMP_OFF + 4) as *const u32) };
        if hi1 == hi2 {
            return ((hi1 as u64) << 32) | (lo as u64);
        }
    }
    #[cfg(not(any(target_arch = "riscv32", target_arch = "riscv64")))]
    {
        0
    }
}

/// Set the hart-0 `mtimecmp` deadline.
///
/// The comparator is split across two stores on RV32: park the high word at
/// `u32::MAX` first, so a half-updated value can never match `mtime`.
#[inline]
pub fn set_mtimecmp(deadline: u64) {
    #[cfg(target_arch = "riscv64")]
    unsafe {
        core::ptr::write_volatile((CLINT_BASE + MTIMECMP_OFF) as *mut u64, deadline)
    }
    #[cfg(target_arch = "riscv32")]
    unsafe {
        core::ptr::write_volatile((CLINT_BASE + MTIMECMP_OFF + 4) as *mut u32, u32::MAX);
        core::ptr::write_volatile((CLINT_BASE + MTIMECMP_OFF) as *mut u32, deadline as u32);
        core::ptr::write_volatile(
            (CLINT_BASE + MTIMECMP_OFF + 4) as *mut u32,
            (deadline >> 32) as u32,
        );
    }
    #[cfg(not(any(target_arch = "riscv32", target_arch = "riscv64")))]
    {
        let _ = deadline;
    }
}
