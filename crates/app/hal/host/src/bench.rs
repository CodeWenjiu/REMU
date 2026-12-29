//! Benchmark step timer: a no-op on a hosted target — the timer is a device on
//! the remu bus, so the hosted backend has nothing to drive.

#[inline]
pub fn bench_start() {}

#[inline]
pub fn bench_stop() {}
