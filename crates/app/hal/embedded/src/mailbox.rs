//! Cross-node mailbox: one 32-bit word FIFO shared by every node of a system.
//!
//! RX-ready is a level interrupt (`MEIP`). A handler installed through
//! [`enable_rx_irq`] must drain every available word before returning, or the
//! line stays asserted and the trap fires again.

use riscv::interrupt::Interrupt;
use riscv::register::mcause;

use crate::addresses::MAILBOX_BASE;

const REG_STATUS: usize = 0x00;
const REG_TX: usize = 0x04;
const REG_RX: usize = 0x08;

const STATUS_RX_READY: u32 = 1 << 0;

/// This backend can carry cross-node mailbox words.
pub const SUPPORTED: bool = true;

static mut HANDLER: Option<fn(usize)> = None;

#[riscv_rt::core_interrupt(Interrupt::MachineExternal)]
fn on_external() {
    let cause = mcause::read().bits();
    unsafe {
        if let Some(handler) = core::ptr::read_volatile(&raw const HANDLER) {
            handler(cause);
        }
    }
}

#[inline]
fn status() -> u32 {
    unsafe { core::ptr::read_volatile((MAILBOX_BASE + REG_STATUS) as *const u32) }
}

/// Whether a word is waiting in RX.
#[inline]
pub fn rx_ready() -> bool {
    status() & STATUS_RX_READY != 0
}

/// Push one word to the shared FIFO. Never blocks.
#[inline]
pub fn send(word: u32) {
    unsafe { core::ptr::write_volatile((MAILBOX_BASE + REG_TX) as *mut u32, word) }
}

/// Pop one word, if RX has any.
#[inline]
pub fn try_recv() -> Option<u32> {
    if rx_ready() {
        Some(unsafe { core::ptr::read_volatile((MAILBOX_BASE + REG_RX) as *const u32) })
    } else {
        None
    }
}

/// Spin until a word arrives, then pop it.
#[inline]
pub fn recv() -> u32 {
    loop {
        if let Some(word) = try_recv() {
            return word;
        }
        core::hint::spin_loop();
    }
}

/// Enable the machine external interrupt and install `handler`. The handler
/// runs in trap context with the raw `mcause` and must drain RX.
///
/// # Safety
///
/// Enables global machine interrupts (`mstatus.MIE`), which can break critical
/// sections or other synchronization.
pub unsafe fn enable_rx_irq(handler: fn(usize)) {
    unsafe {
        core::ptr::write_volatile(&raw mut HANDLER, Some(handler));
        riscv::interrupt::enable_interrupt(Interrupt::MachineExternal);
        riscv::interrupt::enable();
    }
}

/// Mask the machine external interrupt and drop the handler.
pub fn disable_rx_irq() {
    riscv::interrupt::disable_interrupt(Interrupt::MachineExternal);
    unsafe { core::ptr::write_volatile(&raw mut HANDLER, None) };
}
