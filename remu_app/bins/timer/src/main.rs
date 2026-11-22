#![cfg_attr(any(target_os = "none", target_os = "rcore"), no_std, no_main)]
#![allow(unexpected_cfgs)]

//! Timer interrupt demo (remu backend).
//!
//! The `MachineTimer` handler only bumps a tick counter; `main` polls it and
//! prints. This is the classic embedded split between trap context and the
//! main loop.

#[remu_hal::entry]
fn main() -> ! {
    remu_hal::init();

    if !remu_hal::timer::SUPPORTED {
        remu_hal::println!("timer: machine timer interrupts are only available on M-mode RISC-V");
        remu_hal::exit_success();
    }

    // 1000 ms at the CLINT's fixed 10 MHz.
    const PERIOD: u64 = 10_000_000;

    unsafe { remu_hal::timer::start(PERIOD, on_tick) };

    let mut seen = 0u32;
    loop {
        let ticks = unsafe { core::ptr::read_volatile(&raw const TICKS) };
        while seen < ticks {
            seen += 1;
            remu_hal::println!("timer: tick {seen}");
        }
        if seen == 3 {
            break;
        }
    }

    remu_hal::timer::stop();
    remu_hal::println!("timer: PASS ({seen} ticks)");
    remu_hal::exit_success()
}

/// Only the handler writes this; the main loop reads it. Both accesses are
/// volatile, and an aligned 32-bit load/store needs no atomics on one hart.
static mut TICKS: u32 = 0;

fn on_tick(_mcause: usize) {
    unsafe {
        let ticks = core::ptr::read_volatile(&raw const TICKS);
        core::ptr::write_volatile(&raw mut TICKS, ticks.wrapping_add(1));
    }
}
