//! Device MMIO base addresses (must match remu default configuration).

/// UART 16550 base address (default: uart16550@0x1000_0000).
pub(crate) const UART16550_BASE: usize = 0x1000_0000;

/// Mailbox base address (dev-addon `configs/devices/mailbox.conf`).
pub(crate) const MAILBOX_BASE: usize = 0x1000_2000;

/// I2C master base address (dev-addon `configs/devices/i2c.conf`).
pub(crate) const I2C_BASE: usize = 0x1000_3000;

/// Display device base address (default: display@0x8800_0000).
pub(crate) const DISPLAY_BASE: usize = 0x8800_0000;

/// Arm device base address (default: arm@0x8A00_0000).
pub(crate) const ARM_BASE: usize = 0x8A00_0000;

/// Scan device base address (default: scan@0x8B00_0000).
pub(crate) const SCAN_BASE: usize = 0x8B00_0000;

/// Motion task device base address (default: motion@0x8C00_0000).
pub(crate) const MOTION_BASE: usize = 0x8C00_0000;

/// Mouse device base address (default: mouse@0x8800_1000).
pub(crate) const MOUSE_BASE: usize = 0x8800_1000;

/// Keyboard device base address (default: keyboard@0x8800_2000).
pub(crate) const KEYBOARD_BASE: usize = 0x8800_2000;

/// SiFive test finisher base address (default: sifive_test_finisher@0x0010_0000).
#[cfg(not(platform_spike))]
pub(crate) const SIFIVE_TEST_FINISHER_BASE: usize = 0x0010_0000;

/// Benchmark step timer base address (cosim: bench_timer@0x0020_0000).
pub(crate) const BENCH_TIMER_BASE: usize = 0x0020_0000;
