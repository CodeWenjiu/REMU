//! Periodic machine timer interrupt with a user handler.

use riscv::interrupt::Interrupt;
use riscv::register::mcause;

use crate::time::{read_mtime, set_mtimecmp};

/// This backend can raise a machine timer interrupt.
pub const SUPPORTED: bool = true;

static mut HANDLER: Option<fn(usize)> = None;
static mut PERIOD: u64 = 0;

/// Re-arms the comparator and runs the installed handler.
#[riscv_rt::core_interrupt(Interrupt::MachineTimer)]
fn on_timer() {
    let cause = mcause::read().bits();
    unsafe {
        if let Some(handler) = core::ptr::read_volatile(&raw const HANDLER) {
            handler(cause);
        }
        set_mtimecmp(read_mtime() + core::ptr::read_volatile(&raw const PERIOD));
    }
}

/// Start a machine timer interrupt every `period` ticks. `handler` runs in
/// trap context with the raw `mcause`.
///
/// # Safety
///
/// Enables global machine interrupts (`mstatus.MIE`), which can break critical
/// sections or other synchronization.
pub unsafe fn start(period: u64, handler: fn(usize)) {
    unsafe {
        core::ptr::write_volatile(&raw mut PERIOD, period);
        core::ptr::write_volatile(&raw mut HANDLER, Some(handler));
        set_mtimecmp(read_mtime() + period);
        riscv::interrupt::enable_interrupt(Interrupt::MachineTimer);
        riscv::interrupt::enable();
    }
}

/// Stop the periodic interrupt and drop the handler.
pub fn stop() {
    riscv::interrupt::disable_interrupt(Interrupt::MachineTimer);
    unsafe { core::ptr::write_volatile(&raw mut HANDLER, None) };
}
