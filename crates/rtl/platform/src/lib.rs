use rtl_common::fabric::{AddrRange, SlaveKind, SlavePort};

pub fn peripherals(sim: bool) -> Vec<SlavePort> {
    use SlaveKind::{Mmio, ReadSideEffect};
    let device = |name, base, size, kind| SlavePort::new(name, AddrRange::new(base, size), kind, 1);
    let mut devices = vec![
        device(
            "uart16550",
            UART_BASE,
            UART_SIZE,
            if sim { ReadSideEffect } else { Mmio },
        ),
        device("finisher", FINISHER_BASE, FINISHER_SIZE, Mmio),
        device("bench_timer", BENCH_TIMER_BASE, BENCH_TIMER_SIZE, Mmio),
        device("clint", CLINT_BASE, CLINT_SIZE, Mmio),
    ];
    if sim {
        devices.extend([
            device("display", DISPLAY_BASE, DISPLAY_SIZE, Mmio),
            device("arm", ARM_BASE, ARM_SIZE, ReadSideEffect),
            device("scan", SCAN_BASE, SCAN_SIZE, ReadSideEffect),
            device("motion", MOTION_BASE, MOTION_SIZE, ReadSideEffect),
        ]);
    }
    devices
}

pub fn mmio_ranges(sim: bool) -> Vec<AddrRange> {
    peripherals(sim)
        .into_iter()
        .map(|port| port.range)
        .collect()
}

pub const LINE_HZ: u32 = 115_200;
pub const I2C_HZ: u32 = 400_000;
pub const TIME_HZ: u32 = 10_000_000;

pub const CLINT_BASE: u64 = 0x0200_0000;
pub const CLINT_SIZE: u64 = 0x0000_c000;

pub const MEMORY_HZ: u32 = 100_000_000;
pub const MEMORY_CYCLES: u32 = 23;
pub const RAM_BASE: u64 = 0x8000_0000;
pub const RAM_SIZE: u64 = 0x0800_0000;

pub const BENCH_TIMER_BASE: u64 = 0x0020_0000;
pub const BENCH_TIMER_SIZE: u64 = 0x0000_0020;

pub const FINISHER_BASE: u64 = 0x0010_0000;
pub const FINISHER_SIZE: u64 = 0x0000_0004;

pub const UART_BASE: u64 = 0x1000_0000;
pub const UART_SIZE: u64 = 0x0000_0008;

pub const PERIPHERAL_DEVICE_HZ: u32 = 25_000_000;
pub const PERIPHERAL_DEVICE_CYCLES: u32 = 1;
pub const DISPLAY_BASE: u64 = 0x8800_0000;
pub const DISPLAY_SIZE: u64 = 0x0000_4000;

pub const ARM_BASE: u64 = 0x8a00_0000;
pub const ARM_SIZE: u64 = 0x0000_0068;
pub const ARM_SLAVE_ADDR: u32 = 0x10;
pub const SCAN_BASE: u64 = 0x8b00_0000;
pub const SCAN_SIZE: u64 = 0x0000_0120;
pub const SCAN_SLAVE_ADDR: u32 = 0x20;
pub const MOTION_BASE: u64 = 0x8c00_0000;
pub const MOTION_SIZE: u64 = 0x0000_0070;
pub const MOTION_SLAVE_ADDR: u32 = 0x30;
