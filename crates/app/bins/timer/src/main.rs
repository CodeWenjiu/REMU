#![cfg_attr(any(target_os = "none", target_os = "rcore"), no_std, no_main)]
#![allow(unexpected_cfgs)]

//! Timer interrupt demo (remu backend).
//!
//! The `MachineTimer` handler only bumps a tick counter; `main` polls it and
//! prints. This is the classic embedded split between trap context and the
//! main loop.

#[app_hal::entry]
fn main() -> ! {
    app_hal::init();

    if !app_hal::timer::SUPPORTED {
        app_hal::println!("timer: machine timer interrupts are only available on M-mode RISC-V");
        app_hal::exit_success();
    }

    // 5 ms at the CLINT's fixed 10 MHz.
    const PERIOD: u64 = 50_000;

    unsafe { app_hal::timer::start(PERIOD, on_tick) };

    let mut seen = 0u32;
    loop {
        let ticks = unsafe { core::ptr::read_volatile(&raw const TICKS) };
        while seen < ticks {
            seen += 1;
            app_hal::println!("timer: tick {seen}");
        }
        if seen == 3 {
            break;
        }
    }

    app_hal::timer::stop();
    app_hal::println!("timer: PASS ({seen} ticks)");
    app_hal::exit_success()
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
