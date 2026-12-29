#![cfg_attr(any(target_os = "none", target_os = "rcore"), no_std, no_main)]
#![allow(unexpected_cfgs)]

use app_hal::{Box, String, Vec, exit_success};

#[app_hal::entry]
fn main() -> ! {
    app_hal::init();
    app_hal::println!("collection test");

    let mut v: Vec<u32> = Vec::new();
    v.push(1);
    v.push(2);
    v.push(3);
    app_hal::println!("Vec sum: {}", v.iter().sum::<u32>());
    v.extend([4, 5]);
    app_hal::println!("Vec len: {}", v.len());

    let s: String = String::from("hello");
    app_hal::println!("String: {}", s);

    let b: Box<u32> = Box::new(42);
    app_hal::println!("Box: {}", *b);

    exit_success()
}
