#![cfg_attr(any(target_os = "none", target_os = "rcore"), no_std, no_main)]
#![allow(unexpected_cfgs)]

//! Cross-node communication smoke test.
//!
//! `app-args=DEVICE:ROLE`, where DEVICE is `mailbox` or `i2c` and ROLE is
//! `tx` or `rx`. Run one node per role; the devices come from the app's
//! `dev-addons`.

#[cfg(target_os = "none")]
use remu_hal::i2c::I2cError;

#[cfg(target_os = "none")]
const TIMEOUT_TICKS: u64 = 2 * remu_hal::MTIME_TICK_HZ;

#[cfg(target_os = "none")]
const MAILBOX_WORDS: [u32; 3] = [0xC0DE_0001, 0xC0DE_0002, 0xC0DE_0003];

#[cfg(target_os = "none")]
const I2C_TARGET: u8 = 0x48;
#[cfg(target_os = "none")]
const I2C_DATA: u8 = 0x10;
#[cfg(target_os = "none")]
const I2C_DONE: u8 = 0x14;
#[cfg(target_os = "none")]
const I2C_PAYLOAD: [u8; 4] = [0xDE, 0xAD, 0xBE, 0xEF];
#[cfg(target_os = "none")]
const I2C_DONE_FLAG: u8 = 0x5A;

#[cfg(target_os = "none")]
static mut MAILBOX_DONE: bool = false;

#[cfg(target_os = "none")]
fn on_mailbox_rx(_mcause: usize) {
    while let Some(word) = remu_hal::mailbox::try_recv() {
        if word == 0 {
            unsafe { core::ptr::write_volatile(&raw mut MAILBOX_DONE, true) };
        } else {
            remu_hal::println!("comm_test: mailbox word = {word:#010x}");
        }
    }
}

#[cfg(target_os = "none")]
fn mailbox_tx() -> ! {
    for word in MAILBOX_WORDS.into_iter().chain([0]) {
        remu_hal::mailbox::send(word);
    }
    remu_hal::println!("comm_test: mailbox tx PASS");
    remu_hal::exit_success()
}

#[cfg(target_os = "none")]
fn mailbox_rx() -> ! {
    unsafe { remu_hal::mailbox::enable_rx_irq(on_mailbox_rx) };

    let deadline = remu_hal::read_mtime() + TIMEOUT_TICKS;
    while !unsafe { core::ptr::read_volatile(&raw const MAILBOX_DONE) } {
        if remu_hal::read_mtime() >= deadline {
            remu_hal::mailbox::disable_rx_irq();
            remu_hal::println!("comm_test: mailbox rx timeout");
            remu_hal::exit_failure();
        }
        core::hint::spin_loop();
    }

    remu_hal::mailbox::disable_rx_irq();
    remu_hal::println!("comm_test: mailbox rx PASS");
    remu_hal::exit_success()
}

#[cfg(target_os = "none")]
fn i2c_tx() -> ! {
    let mut i2c = remu_hal::i2c::I2c::new();
    let mut block = [0u8; 6];
    block[0] = I2C_DATA;
    block[1..5].copy_from_slice(&I2C_PAYLOAD);
    block[5] = I2C_DONE_FLAG;

    let deadline = remu_hal::read_mtime() + TIMEOUT_TICKS;
    loop {
        match i2c.write(I2C_TARGET, &block) {
            Ok(()) => break,
            Err(I2cError::Nack) if remu_hal::read_mtime() < deadline => {}
            Err(_) => {
                remu_hal::println!("comm_test: i2c tx failed");
                remu_hal::exit_failure();
            }
        }
    }

    remu_hal::println!("comm_test: i2c tx PASS");
    remu_hal::exit_success()
}

#[cfg(target_os = "none")]
fn i2c_rx() -> ! {
    let mut i2c = remu_hal::i2c::I2c::new();
    let deadline = remu_hal::read_mtime() + TIMEOUT_TICKS;

    let mut done = [0u8; 1];
    loop {
        match i2c.write_read(I2C_TARGET, &[I2C_DONE], &mut done) {
            Ok(()) if done[0] == I2C_DONE_FLAG => break,
            Ok(()) | Err(I2cError::Nack) => {
                if remu_hal::read_mtime() >= deadline {
                    remu_hal::println!("comm_test: i2c rx timeout");
                    remu_hal::exit_failure();
                }
            }
            Err(_) => {
                remu_hal::println!("comm_test: i2c rx failed");
                remu_hal::exit_failure();
            }
        }
        core::hint::spin_loop();
    }

    let mut payload = [0u8; I2C_PAYLOAD.len()];
    if i2c
        .write_read(I2C_TARGET, &[I2C_DATA], &mut payload)
        .is_err()
        || payload != I2C_PAYLOAD
    {
        remu_hal::println!("comm_test: i2c rx FAIL {payload:?}");
        remu_hal::exit_failure();
    }

    for byte in payload {
        remu_hal::println!("comm_test: i2c byte = {byte:#04x}");
    }
    remu_hal::println!("comm_test: i2c rx PASS");
    remu_hal::exit_success()
}

#[cfg(target_os = "none")]
#[remu_hal::entry]
fn main() -> ! {
    remu_hal::init();

    let args = remu_hal::app_args();
    let (device, role) = args
        .split_once(':')
        .map(|(device, role)| (device.trim(), role.trim()))
        .unwrap_or(("", ""));

    match (device, role) {
        ("mailbox", "tx") => mailbox_tx(),
        ("mailbox", "rx") => mailbox_rx(),
        ("i2c", "tx") => i2c_tx(),
        ("i2c", "rx") => i2c_rx(),
        _ => {
            remu_hal::println!("comm_test: usage: app-args=DEVICE:ROLE (mailbox|i2c : tx|rx)");
            remu_hal::exit_failure();
        }
    }
}

#[cfg(not(target_os = "none"))]
#[remu_hal::entry]
fn main() -> ! {
    remu_hal::println!("comm_test: only remu bare-metal targets have these devices");
    remu_hal::exit_failure()
}
