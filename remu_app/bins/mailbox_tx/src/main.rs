#![cfg_attr(any(target_os = "none", target_os = "rcore"), no_std, no_main)]
#![allow(unexpected_cfgs)]

//! Mailbox sender: push three words and a zero sentinel, then exit.

#[remu_hal::entry]
fn main() -> ! {
    remu_hal::init();

    if !remu_hal::mailbox::SUPPORTED {
        remu_hal::println!("mailbox_tx: mailbox is only available on remu bare-metal targets");
        remu_hal::exit_failure();
    }

    for word in [0xC0DE_0001, 0xC0DE_0002, 0xC0DE_0003, 0] {
        remu_hal::mailbox::send(word);
    }
    remu_hal::println!("mailbox_tx: PASS");

    remu_hal::exit_success()
}
