//! Periodic machine timer interrupt.
//!
//! Only bare-metal RISC-V has a machine timer interrupt; the other arms report
//! [`SUPPORTED`] = `false` so apps can branch without target cfgs.

/// Whether this platform can raise a machine timer interrupt.
#[cfg(target_os = "none")]
pub use remu_hal_embedded::timer::SUPPORTED;
#[cfg(not(target_os = "none"))]
pub const SUPPORTED: bool = false;

/// Start a machine timer interrupt every `period` ticks. `handler` runs in
/// trap context with the raw `mcause`.
///
/// # Safety
///
/// Enables global machine interrupts (`mstatus.MIE`), which can break critical
/// sections or other synchronization.
#[cfg(target_os = "none")]
pub use remu_hal_embedded::timer::start;
#[cfg(not(target_os = "none"))]
pub unsafe fn start(period: u64, handler: fn(usize)) {
    let _ = (period, handler);
}

/// Stop the periodic interrupt and drop the handler.
#[cfg(target_os = "none")]
pub use remu_hal_embedded::timer::stop;
#[cfg(not(target_os = "none"))]
pub fn stop() {}
