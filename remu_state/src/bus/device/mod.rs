remu_macro::mod_prv!(
    arm,
    scan,
    motion,
    display,
    mouse,
    keyboard,
    mailbox,
    i2c,
    uart_simple,
    uart16550,
    sifive_test_finisher,
    clint
);

use std::backtrace::Backtrace;
use std::str::FromStr;

use crate::bus::memory::MemRegionSpec;
use crate::bus::{BusError, parse_usize_allow_hex_underscore};

pub(crate) use crate::bus::resources::{
    AuxRequest, AuxWindow, DeviceContext, DisplayState, I2cHost, KeyboardState, MailboxHost,
    MouseState, WindowHost, WorldHost,
};

pub(crate) trait DeviceAccess: Send + Sync {
    fn name(&self) -> &str;
    fn size(&self) -> usize;

    /// Widest single access this device implements. An XLEN-wide access that
    /// starts inside the window is folded down to this width: a masked 64-bit
    /// write to a 32-bit device becomes per-4-byte-group read-modify-writes (the
    /// byte strobes are honoured), and a 64-bit read composes the covered 32-bit
    /// groups. Default 32 (plain registers); a device with real 64-bit registers
    /// (CLINT) raises it so those accesses stay atomic.
    fn access_width(&self) -> usize {
        32
    }

    /// Extra memory regions this device requires (e.g. a framebuffer). These are
    /// appended to the bus memory map before `Bus::new` builds `Memory`.
    /// Default: none.
    fn extra_mem_regions(&self) -> Vec<MemRegionSpec> {
        Vec::new()
    }

    /// Attach a memory region pointer to this device (called after `Memory` is
    /// built, for devices whose `extra_mem_regions` were allocated). Default: no-op.
    fn attach_mem_region(&mut self, base: usize, ptr: *mut u8, size: usize) {
        let _ = (base, ptr, size);
    }

    /// Inject the device dependency context. Called right after construction,
    /// before `attach_mem_region`. Default: no-op.
    fn attach_context(&mut self, ctx: &DeviceContext) {
        let _ = ctx;
    }

    /// Interrupt lines this device asserts right now, as a `mip` bitmap.
    ///
    /// Only devices whose [`DeviceKind::irq_lines`] is non-zero are ever asked.
    /// A device holds no notion of "now": it evaluates its condition when
    /// asked, reading whatever clock it depends on inside this method.
    fn irq_pending(&self) -> u32 {
        0
    }

    fn read_8(&mut self, offset: usize) -> Result<u8, BusError> {
        let _ = offset;
        Err(BusError::UnsupportedAccessWidth(8, Backtrace::capture()))
    }
    fn read_16(&mut self, offset: usize) -> Result<u16, BusError> {
        let _ = offset;
        Err(BusError::UnsupportedAccessWidth(16, Backtrace::capture()))
    }
    fn read_32(&mut self, offset: usize) -> Result<u32, BusError> {
        let _ = offset;
        Err(BusError::UnsupportedAccessWidth(32, Backtrace::capture()))
    }
    fn read_64(&mut self, offset: usize) -> Result<u64, BusError> {
        let _ = offset;
        Err(BusError::UnsupportedAccessWidth(64, Backtrace::capture()))
    }
    fn read_128(&mut self, offset: usize) -> Result<u128, BusError> {
        let _ = offset;
        Err(BusError::UnsupportedAccessWidth(128, Backtrace::capture()))
    }

    fn write_8(&mut self, offset: usize, value: u8) -> Result<(), BusError> {
        let _ = (offset, value);
        Err(BusError::UnsupportedAccessWidth(8, Backtrace::capture()))
    }
    fn write_16(&mut self, offset: usize, value: u16) -> Result<(), BusError> {
        let _ = (offset, value);
        Err(BusError::UnsupportedAccessWidth(16, Backtrace::capture()))
    }
    fn write_32(&mut self, offset: usize, value: u32) -> Result<(), BusError> {
        let _ = (offset, value);
        Err(BusError::UnsupportedAccessWidth(32, Backtrace::capture()))
    }
    fn write_64(&mut self, offset: usize, value: u64) -> Result<(), BusError> {
        let _ = (offset, value);
        Err(BusError::UnsupportedAccessWidth(64, Backtrace::capture()))
    }
    fn write_128(&mut self, offset: usize, value: u128) -> Result<(), BusError> {
        let _ = (offset, value);
        Err(BusError::UnsupportedAccessWidth(128, Backtrace::capture()))
    }
}

/// MMIO device kind: fixed set, matches [`instantiate_device`].
/// Parsed from `--dev` before `@` (snake_case strings); clap uses [`DeviceConfig`]'s [`FromStr`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeviceKind {
    UartSimple,
    Uart16550,
    Clint,
    SifiveTestFinisher,
    Display,
    Mouse,
    Keyboard,
    Arm,
    Scan,
    Motion,
    Mailbox,
    I2c,
}

impl DeviceKind {
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UartSimple => "uart_simple",
            Self::Uart16550 => "uart16550",
            Self::Clint => "clint",
            Self::SifiveTestFinisher => "sifive_test_finisher",
            Self::Display => "display",
            Self::Mouse => "mouse",
            Self::Keyboard => "keyboard",
            Self::Arm => "arm",
            Self::Scan => "scan",
            Self::Motion => "motion",
            Self::Mailbox => "mailbox",
            Self::I2c => "i2c",
        }
    }

    /// The interrupt lines this kind of device can drive, as a `mip` bitmap.
    /// 0 = the device has no interrupt output at all.
    #[inline]
    pub const fn irq_lines(self) -> u32 {
        match self {
            // Core-local software and timer interrupts.
            Self::Clint => remu_isa::isa::reg::irq::MSIP | remu_isa::isa::reg::irq::MTIP,
            // RX-ready is delivered as a machine external interrupt.
            Self::Mailbox => remu_isa::isa::reg::irq::MEIP,
            _ => 0,
        }
    }
}

impl FromStr for DeviceKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim() {
            "uart_simple" => Ok(Self::UartSimple),
            "uart16550" => Ok(Self::Uart16550),
            "clint" => Ok(Self::Clint),
            "sifive_test_finisher" => Ok(Self::SifiveTestFinisher),
            "display" => Ok(Self::Display),
            "mouse" => Ok(Self::Mouse),
            "keyboard" => Ok(Self::Keyboard),
            "arm" => Ok(Self::Arm),
            "scan" => Ok(Self::Scan),
            "motion" => Ok(Self::Motion),
            "mailbox" => Ok(Self::Mailbox),
            "i2c" => Ok(Self::I2c),
            _ => Err(format!(
                "unknown device kind {s:?}; expected uart_simple, uart16550, clint, sifive_test_finisher, display, mouse, keyboard, arm, scan, motion, mailbox, i2c"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceConfig {
    pub kind: DeviceKind,
    pub start: usize,
}

impl FromStr for DeviceConfig {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let input = s.trim();
        if input.is_empty() {
            return Err("empty device spec".to_string());
        }

        let (kind_str, start_str) = input.split_once('@').ok_or_else(|| {
            "invalid device spec: missing '@' (expected <kind>@<start>)".to_string()
        })?;

        let kind = DeviceKind::from_str(kind_str)?;
        let start = parse_usize_allow_hex_underscore(start_str, "device address")?;

        Ok(DeviceConfig { kind, start })
    }
}

pub(crate) fn instantiate_device(kind: DeviceKind, ctx: &DeviceContext) -> Box<dyn DeviceAccess> {
    let mut dev: Box<dyn DeviceAccess> = match kind {
        DeviceKind::UartSimple => Box::new(uart_simple::SimpleUart::new()),
        DeviceKind::Uart16550 => Box::new(uart16550::Uart16550::new()),
        DeviceKind::SifiveTestFinisher => Box::new(sifive_test_finisher::SifiveTestFinisher::new()),
        DeviceKind::Clint => Box::new(clint::Clint::new()),
        DeviceKind::Display => Box::new(display::Display::new()),
        DeviceKind::Mouse => Box::new(mouse::Mouse::new()),
        DeviceKind::Keyboard => Box::new(keyboard::Keyboard::new()),
        DeviceKind::Arm => Box::new(arm::Arm::new()),
        DeviceKind::Scan => Box::new(scan::Scan::new()),
        DeviceKind::Motion => Box::new(motion::Motion::new()),
        DeviceKind::Mailbox => Box::new(mailbox::Mailbox::new()),
        DeviceKind::I2c => Box::new(i2c::I2c::new()),
    };
    // Uniform dependency injection: every device gets the context; only those
    // that need it pull from it.
    dev.attach_context(ctx);
    dev
}
