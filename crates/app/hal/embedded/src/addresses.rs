pub(crate) const UART16550_BASE: usize = remu_platform::UART_BASE as usize;
#[cfg(not(platform_spike))]
pub(crate) const SIFIVE_TEST_FINISHER_BASE: usize = remu_platform::FINISHER_BASE as usize;
pub(crate) const BENCH_TIMER_BASE: usize = remu_platform::BENCH_TIMER_BASE as usize;
pub(crate) const MAILBOX_BASE: usize = remu_platform::MAILBOX_BASE as usize;
pub(crate) const I2C_BASE: usize = remu_platform::I2C_BASE as usize;
pub(crate) const DISPLAY_BASE: usize = remu_platform::DISPLAY_BASE as usize;
pub(crate) const MOUSE_BASE: usize = remu_platform::MOUSE_BASE as usize;
pub(crate) const KEYBOARD_BASE: usize = remu_platform::KEYBOARD_BASE as usize;
pub(crate) const ARM_BASE: usize = remu_platform::ARM_BASE as usize;
pub(crate) const SCAN_BASE: usize = remu_platform::SCAN_BASE as usize;
pub(crate) const MOTION_BASE: usize = remu_platform::MOTION_BASE as usize;
