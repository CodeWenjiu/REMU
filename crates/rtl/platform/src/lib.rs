pub use remu_platform::{
    ARM_BASE, ARM_SIZE, BENCH_TIMER_BASE, BENCH_TIMER_SIZE, CLINT_BASE, CLINT_SIZE, DISPLAY_BASE,
    FINISHER_BASE, FINISHER_SIZE, MOTION_BASE, RAM_BASE, RAM_SIZE, SCAN_BASE, TIME_HZ, UART_BASE,
    UART_SIZE,
};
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

pub const MEMORY_HZ: u32 = 100_000_000;
pub const MEMORY_CYCLES: u32 = 23;

pub const PERIPHERAL_DEVICE_HZ: u32 = 25_000_000;
pub const PERIPHERAL_DEVICE_CYCLES: u32 = 1;
pub const DISPLAY_SIZE: u64 = 0x0000_4000;

pub const ARM_SLAVE_ADDR: u32 = 0x10;
pub const SCAN_SIZE: u64 = 0x0000_0120;
pub const SCAN_SLAVE_ADDR: u32 = 0x20;
pub const MOTION_SIZE: u64 = 0x0000_0070;
pub const MOTION_SLAVE_ADDR: u32 = 0x30;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arm_window_includes_the_last_joint_but_not_the_next_word() {
        let arm = peripherals(true)
            .into_iter()
            .find(|port| port.name == "arm")
            .unwrap();
        let last = ARM_BASE + 0x68;
        assert!(arm.range.contains(last));
        assert!(arm.range.contains(last + 3));
        assert!(!arm.range.contains(last + 4));
        assert!(!mmio_ranges(false).iter().any(|range| range.contains(last)));
    }

    #[test]
    fn display_window_includes_the_input_devices_only_in_simulation() {
        for sim in [false, true] {
            let windows = mmio_ranges(sim);
            for base in [
                DISPLAY_BASE,
                remu_platform::MOUSE_BASE,
                remu_platform::KEYBOARD_BASE,
            ] {
                assert_eq!(windows.iter().any(|range| range.contains(base)), sim);
            }
        }
    }
}
