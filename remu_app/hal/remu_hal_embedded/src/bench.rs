//! Benchmark step timer: the two stores a workload puts around its measured region.

use core::ptr::write_volatile;

use crate::addresses::BENCH_TIMER_BASE;

const REG_START: usize = 0x00;
const REG_STOP: usize = 0x04;

/// Start the timer: the running counter clears and runs.
#[inline]
pub fn bench_start() {
    // Safety: the timer window is a device on the bus; the store aliases no memory.
    unsafe { write_volatile((BENCH_TIMER_BASE + REG_START) as *mut u32, 0) }
}

/// Stop the timer: the interval is latched and folded into the aggregates.
#[inline]
pub fn bench_stop() {
    // Safety: the timer window is a device on the bus; the store aliases no memory.
    unsafe { write_volatile((BENCH_TIMER_BASE + REG_STOP) as *mut u32, 0) }
}
