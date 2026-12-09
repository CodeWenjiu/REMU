#![cfg_attr(any(target_os = "none", target_os = "rcore"), no_std, no_main)]
#![allow(unexpected_cfgs)]

//! Mailbox receiver: RX-ready interrupts, drained word by word in the handler.

static mut DONE: bool = false;

fn on_rx(_mcause: usize) {
    while let Some(word) = remu_hal::mailbox::try_recv() {
        if word == 0 {
            unsafe { core::ptr::write_volatile(&raw mut DONE, true) };
        } else {
            remu_hal::println!("mailbox_rx: word = {word:#010x}");
        }
    }
}

#[remu_hal::entry]
fn main() -> ! {
    remu_hal::init();

    if !remu_hal::mailbox::SUPPORTED {
        remu_hal::println!("mailbox_rx: mailbox is only available on remu bare-metal targets");
        remu_hal::exit_failure();
    }

    unsafe { remu_hal::mailbox::enable_rx_irq(on_rx) };

    while !unsafe { core::ptr::read_volatile(&raw const DONE) } {
        core::hint::spin_loop();
    }

    remu_hal::mailbox::disable_rx_irq();
    remu_hal::println!("mailbox_rx: PASS");
    remu_hal::exit_success()
}
