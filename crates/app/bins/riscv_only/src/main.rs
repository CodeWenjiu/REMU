#![cfg_attr(any(target_os = "none", target_os = "rcore"), no_std, no_main)]
#![allow(unexpected_cfgs)]

use app_hal::exit_success;

#[app_hal::entry]
fn main() -> ! {
    app_hal::init();
    app_hal::println!("riscv_only: only RISC-V targets are supported");

    exit_success()
}
