//! Cross-node mailbox: a 32-bit word FIFO shared by every node of a system.
//!
//! Only bare-metal RISC-V has the device; the other arms report
//! [`SUPPORTED`] = `false` and expose inert stubs.

/// Whether this platform has a mailbox device.
#[cfg(target_os = "none")]
pub use remu_hal_embedded::mailbox::SUPPORTED;
#[cfg(not(target_os = "none"))]
pub const SUPPORTED: bool = false;

/// Whether a word is waiting in RX.
#[cfg(target_os = "none")]
pub use remu_hal_embedded::mailbox::rx_ready;
#[cfg(not(target_os = "none"))]
pub fn rx_ready() -> bool {
    false
}

/// Push one word to the shared FIFO. Never blocks.
#[cfg(target_os = "none")]
pub use remu_hal_embedded::mailbox::send;
#[cfg(not(target_os = "none"))]
pub fn send(word: u32) {
    let _ = word;
}

/// Pop one word, if RX has any.
#[cfg(target_os = "none")]
pub use remu_hal_embedded::mailbox::try_recv;
#[cfg(not(target_os = "none"))]
pub fn try_recv() -> Option<u32> {
    None
}

/// Spin until a word arrives, then pop it.
#[cfg(target_os = "none")]
pub use remu_hal_embedded::mailbox::recv;
#[cfg(not(target_os = "none"))]
pub fn recv() -> u32 {
    0
}

/// Enable the machine external interrupt; the handler must drain RX.
///
/// # Safety
///
/// Enables global machine interrupts (`mstatus.MIE`), which can break critical
/// sections or other synchronization.
#[cfg(target_os = "none")]
pub use remu_hal_embedded::mailbox::enable_rx_irq;
/// Inert stub: no interrupt is wired on this platform.
///
/// # Safety
///
/// Inert because [`SUPPORTED`] is `false`; no global state is touched.
#[cfg(not(target_os = "none"))]
pub unsafe fn enable_rx_irq(handler: fn(usize)) {
    let _ = handler;
}

/// Mask the machine external interrupt and drop the handler.
#[cfg(target_os = "none")]
pub use remu_hal_embedded::mailbox::disable_rx_irq;
#[cfg(not(target_os = "none"))]
pub fn disable_rx_irq() {}
