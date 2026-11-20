#![cfg_attr(any(target_os = "none", target_os = "rcore"), no_std, no_main)]
#![allow(unexpected_cfgs)]

use remu_hal::exit_success;

#[remu_hal::entry]
fn main() -> ! {
    remu_hal::init();
    remu_hal::println!("riscv_only: only RISC-V targets are supported");

    exit_success()
}
