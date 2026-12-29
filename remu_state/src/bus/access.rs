use remu_isa::Xlen;
use remu_isa::isa::IsaDef;

use crate::bus::{Bus, BusError, BusObserver};

/// XLEN-wide bus word: maps one bus word (`u32` or `u64`) onto the concrete
/// access width. Backends whose bus width follows XLEN (e.g. the cosim DPI
/// boundary) read/write through [`Bus::read_word`] / [`Bus::write_word_masked`]
/// instead of branching on `XLEN::BITS`.
pub trait BusWord: Xlen {
    fn read_bus<I: IsaDef, O: BusObserver>(
        bus: &mut Bus<I, O>,
        addr: usize,
    ) -> Result<Self, BusError>;
    fn write_bus_masked<I: IsaDef, O: BusObserver>(
        bus: &mut Bus<I, O>,
        addr: usize,
        data: Self,
        wstrb: u32,
    ) -> Result<(), BusError>;
}

impl BusWord for u32 {
    #[inline(always)]
    fn read_bus<I: IsaDef, O: BusObserver>(
        bus: &mut Bus<I, O>,
        addr: usize,
    ) -> Result<Self, BusError> {
        bus.read_32(addr)
    }

    #[inline(always)]
    fn write_bus_masked<I: IsaDef, O: BusObserver>(
        bus: &mut Bus<I, O>,
        addr: usize,
        data: Self,
        wstrb: u32,
    ) -> Result<(), BusError> {
        bus.write_32_masked(addr, data, wstrb)
    }
}

impl BusWord for u64 {
    #[inline(always)]
    fn read_bus<I: IsaDef, O: BusObserver>(
        bus: &mut Bus<I, O>,
        addr: usize,
    ) -> Result<Self, BusError> {
        bus.read_64(addr)
    }

    #[inline(always)]
    fn write_bus_masked<I: IsaDef, O: BusObserver>(
        bus: &mut Bus<I, O>,
        addr: usize,
        data: Self,
        wstrb: u32,
    ) -> Result<(), BusError> {
        bus.write_64_masked(addr, data, wstrb)
    }
}

/// Merge masked bytes into `old` (little-endian byte lanes: strobe bit i enables byte i).
#[inline(always)]
fn merge_masked_32(old: u32, data: u32, wstrb: u32) -> u32 {
    let mut merged = old;
    for i in 0..4 {
        if (wstrb & (1 << i)) != 0 {
            let mask = 0xffu32 << (i * 8);
            merged = (merged & !mask) | (data & mask);
        }
    }
    merged
}

/// 64-bit counterpart of [`merge_masked_32`].
#[inline(always)]
fn merge_masked_64(old: u64, data: u64, wstrb: u32) -> u64 {
    let mut merged = old;
    for i in 0..8 {
        if (wstrb & (1 << i)) != 0 {
            let mask = 0xffu64 << (i * 8);
            merged = (merged & !mask) | (data & mask);
        }
    }
    merged
}

impl<I: IsaDef, O: BusObserver> Bus<I, O> {
    /// Fast path: only the RAM dcache hit. Returns `Some(v)` on hit, `None` on
    /// miss with **no refill side-effect** (see `Memory::read_8_hit`). Inlined
    /// into the hot path so a hit costs no function call and no error
    /// construction. On `None`, callers must fall back to `read_8_slow_err`,
    /// which does the full (single) refill and error path.
    #[inline(always)]
    pub fn read_8_fast(&mut self, addr: usize) -> Option<u8> {
        self.memory.read_8_hit(addr)
    }

    /// Slow path: full lookup (memory miss -> device -> unmapped) that constructs
    /// a detailed `BusError` (incl. backtrace). Out-of-line so the large error
    /// path does not bloat / de-inline the hot path.
    #[inline(never)]
    pub fn read_8_slow_err(&mut self, addr: usize) -> Result<u8, BusError> {
        self.read_8_impl::<true>(addr)
    }

    #[inline(always)]
    pub(crate) fn read_8_impl<const NOTIFY_OBSERVER: bool>(
        &mut self,
        addr: usize,
    ) -> Result<u8, BusError> {
        if let Some(v) = self.memory.read_8(addr) {
            return Ok(v);
        }

        if let Some(d) = self.find_device_mut(addr..addr + 1) {
            let val = d.1.read_8(addr - d.0)?;
            if O::ENABLED && NOTIFY_OBSERVER {
                self.observer.on_mmio_read_8(addr, val);
            }
            return Ok(val);
        }

        Err(BusError::unmapped(addr))
    }

    #[inline(always)]
    pub fn read_8(&mut self, addr: usize) -> Result<u8, BusError> {
        self.read_8_impl::<true>(addr)
    }

    /// Fast path: only the RAM dcache hit. See `read_8_fast`.
    #[inline(always)]
    pub fn read_16_fast(&mut self, addr: usize) -> Option<u16> {
        self.memory.read_16_hit(addr)
    }

    /// Slow path: full lookup with detailed error. See `read_8_slow_err`.
    #[inline(never)]
    pub fn read_16_slow_err(&mut self, addr: usize) -> Result<u16, BusError> {
        self.read_16_impl::<true>(addr)
    }

    #[inline(always)]
    pub(crate) fn read_16_impl<const NOTIFY_OBSERVER: bool>(
        &mut self,
        addr: usize,
    ) -> Result<u16, BusError> {
        if let Some(v) = self.memory.read_16(addr) {
            return Ok(v);
        }

        if let Some(d) = self.find_device_mut(addr..addr + 2) {
            let val = d.1.read_16(addr - d.0)?;
            if O::ENABLED && NOTIFY_OBSERVER {
                self.observer.on_mmio_read_16(addr, val);
            }
            return Ok(val);
        }

        Err(BusError::unmapped(addr))
    }

    #[inline(always)]
    pub fn read_16(&mut self, addr: usize) -> Result<u16, BusError> {
        self.read_16_impl::<true>(addr)
    }

    /// Fast path: only the RAM dcache hit. Returns `Some(v)` on hit, `None` on
    /// miss with **no refill side-effect**. Inlined into the hot path so a hit
    /// costs no function call and no error construction. On `None`, callers must
    /// fall back to `read_32_slow_err` for the full (single refill) error path.
    #[inline(always)]
    pub fn read_32_fast(&mut self, addr: usize) -> Option<u32> {
        self.memory.read_32_hit(addr)
    }

    /// Slow path: full lookup (memory miss -> device -> unmapped) that constructs
    /// a detailed `BusError` (incl. backtrace). Out-of-line so the large error
    /// path does not bloat / de-inline the hot path.
    #[inline(never)]
    pub fn peek_memory_32(&mut self, addr: usize) -> Option<u32> {
        self.memory.read_32(addr)
    }

    #[inline(always)]
    pub fn read_32_slow_err(&mut self, addr: usize) -> Result<u32, BusError> {
        self.read_32_impl::<true>(addr)
    }

    #[inline(always)]
    pub(crate) fn read_32_impl<const NOTIFY_OBSERVER: bool>(
        &mut self,
        addr: usize,
    ) -> Result<u32, BusError> {
        if let Some(v) = self.memory.read_32(addr) {
            return Ok(v);
        }

        if let Some(d) = self.find_device_mut(addr..addr + 4) {
            let val = d.1.read_32(addr - d.0)?;
            if O::ENABLED && NOTIFY_OBSERVER {
                self.observer.on_mmio_read_32(addr, val);
            }
            return Ok(val);
        }

        Err(BusError::unmapped(addr))
    }

    #[inline(always)]
    pub fn read_32(&mut self, addr: usize) -> Result<u32, BusError> {
        self.read_32_impl::<true>(addr)
    }

    /// Fast path: only the RAM dcache hit. See `read_32_fast`.
    #[inline(always)]
    pub fn read_64_fast(&mut self, addr: usize) -> Option<u64> {
        self.memory.read_64_hit(addr)
    }

    /// Slow path: full lookup with detailed error. See `read_32_slow_err`.
    #[inline(never)]
    pub fn read_64_slow_err(&mut self, addr: usize) -> Result<u64, BusError> {
        self.read_64_impl::<true>(addr)
    }

    #[inline(always)]
    pub(crate) fn read_64_impl<const NOTIFY_OBSERVER: bool>(
        &mut self,
        addr: usize,
    ) -> Result<u64, BusError> {
        if let Some(v) = self.memory.read_64(addr) {
            return Ok(v);
        }

        // A 64-bit access may start inside a narrower device window: read the
        // 32-bit groups the window covers and zero the rest of the word.
        if let Some((base, dev)) = self.find_device_at(addr) {
            let off = addr - base;
            let val = if dev.access_width() >= 64 && off + 8 <= dev.size() {
                dev.read_64(off)?
            } else {
                let lo = dev.read_32(off)?;
                let hi = if off + 8 <= dev.size() {
                    dev.read_32(off + 4)?
                } else {
                    0
                };
                u64::from(lo) | (u64::from(hi) << 32)
            };
            if O::ENABLED && NOTIFY_OBSERVER {
                self.observer.on_mmio_read_64(addr, val);
            }
            return Ok(val);
        }

        Err(BusError::unmapped(addr))
    }

    #[inline(always)]
    pub fn read_64(&mut self, addr: usize) -> Result<u64, BusError> {
        self.read_64_impl::<true>(addr)
    }

    /// Fast path: only the RAM dcache hit. See `read_32_fast`.
    #[inline(always)]
    pub fn read_128_fast(&mut self, addr: usize) -> Option<u128> {
        self.memory.read_128_hit(addr)
    }

    /// Slow path: full lookup with detailed error. See `read_32_slow_err`.
    #[inline(never)]
    pub fn read_128_slow_err(&mut self, addr: usize) -> Result<u128, BusError> {
        self.read_128_impl::<true>(addr)
    }

    #[inline(always)]
    pub(crate) fn read_128_impl<const NOTIFY_OBSERVER: bool>(
        &mut self,
        addr: usize,
    ) -> Result<u128, BusError> {
        if let Some(v) = self.memory.read_128(addr) {
            return Ok(v);
        }

        if let Some(d) = self.find_device_mut(addr..addr + 16) {
            let val = d.1.read_128(addr - d.0)?;
            if O::ENABLED && NOTIFY_OBSERVER {
                self.observer.on_mmio_read_128(addr, val);
            }
            return Ok(val);
        }

        Err(BusError::unmapped(addr))
    }

    #[inline(always)]
    pub fn read_128(&mut self, addr: usize) -> Result<u128, BusError> {
        self.read_128_impl::<true>(addr)
    }

    #[inline(always)]
    pub fn read_bytes(&mut self, addr: usize, buf: &mut [u8]) -> Result<(), BusError> {
        if self.memory.read_bytes(addr, buf).is_some() {
            return Ok(());
        }

        Err(BusError::unmapped(addr))
    }

    /// Fast path: write to RAM dcache hit directly. On hit returns `Some(())`;
    /// `None` means miss (MMIO / unmapped) with **no refill side-effect** (see
    /// `Memory::write_8_hit`). Memory-write observer notification is kept (it is
    /// compile-time eliminated for observers with `ENABLED == false`).
    #[inline(always)]
    pub fn write_8_fast(&mut self, addr: usize, value: u8) -> Option<()> {
        let hit = self.memory.write_8_hit(addr, value);
        if hit.is_some() && O::ENABLED {
            self.observer.on_mem_write_8(addr, value);
        }
        hit
    }

    /// Slow path: full lookup with detailed error. See `read_32_slow_err`.
    #[inline(never)]
    pub fn write_8_slow_err(&mut self, addr: usize, value: u8) -> Result<(), BusError> {
        self.write_8_impl::<true>(addr, value)
    }

    #[inline(always)]
    pub(crate) fn write_8_impl<const NOTIFY_OBSERVER: bool>(
        &mut self,
        addr: usize,
        value: u8,
    ) -> Result<(), BusError> {
        if self.memory.write_8(addr, value).is_some() {
            if O::ENABLED && NOTIFY_OBSERVER {
                self.observer.on_mem_write_8(addr, value);
            }

            return Ok(());
        }

        if let Some(d) = self.find_device_mut(addr..addr + 1) {
            d.1.write_8(addr - d.0, value)?;

            if O::ENABLED && NOTIFY_OBSERVER {
                self.observer.on_mmio_write_8(addr, value);
            }

            return Ok(());
        }

        Err(BusError::unmapped(addr))
    }

    #[inline(always)]
    pub fn write_8(&mut self, addr: usize, value: u8) -> Result<(), BusError> {
        self.write_8_impl::<true>(addr, value)
    }

    /// Fast path: write to RAM (dcache hit). See `write_8_fast`.
    #[inline(always)]
    pub fn write_16_fast(&mut self, addr: usize, value: u16) -> Option<()> {
        let hit = self.memory.write_16_hit(addr, value);
        if hit.is_some() && O::ENABLED {
            self.observer.on_mem_write_16(addr, value);
        }
        hit
    }

    /// Slow path: full lookup with detailed error.
    #[inline(never)]
    pub fn write_16_slow_err(&mut self, addr: usize, value: u16) -> Result<(), BusError> {
        self.write_16_impl::<true>(addr, value)
    }

    #[inline(always)]
    pub(crate) fn write_16_impl<const NOTIFY_OBSERVER: bool>(
        &mut self,
        addr: usize,
        value: u16,
    ) -> Result<(), BusError> {
        if self.memory.write_16(addr, value).is_some() {
            if O::ENABLED && NOTIFY_OBSERVER {
                self.observer.on_mem_write_16(addr, value);
            }

            return Ok(());
        }

        if let Some(d) = self.find_device_mut(addr..addr + 2) {
            d.1.write_16(addr - d.0, value)?;

            if O::ENABLED && NOTIFY_OBSERVER {
                self.observer.on_mmio_write_16(addr, value);
            }

            return Ok(());
        }

        Err(BusError::unmapped(addr))
    }

    #[inline(always)]
    pub fn write_16(&mut self, addr: usize, value: u16) -> Result<(), BusError> {
        self.write_16_impl::<true>(addr, value)
    }

    /// Fast path: write to RAM (dcache hit). See `write_8_fast`.
    #[inline(always)]
    pub fn write_32_fast(&mut self, addr: usize, value: u32) -> Option<()> {
        let hit = self.memory.write_32_hit(addr, value);
        if hit.is_some() && O::ENABLED {
            self.observer.on_mem_write_32(addr, value);
        }
        hit
    }

    /// Slow path: full lookup with detailed error.
    #[inline(never)]
    pub fn write_32_slow_err(&mut self, addr: usize, value: u32) -> Result<(), BusError> {
        self.write_32_impl::<true>(addr, value)
    }

    #[inline(always)]
    pub(crate) fn write_32_impl<const NOTIFY_OBSERVER: bool>(
        &mut self,
        addr: usize,
        value: u32,
    ) -> Result<(), BusError> {
        if self.memory.write_32(addr, value).is_some() {
            if O::ENABLED && NOTIFY_OBSERVER {
                self.observer.on_mem_write_32(addr, value);
            }

            return Ok(());
        }

        if let Some(d) = self.find_device_mut(addr..addr + 4) {
            d.1.write_32(addr - d.0, value)?;

            if O::ENABLED && NOTIFY_OBSERVER {
                self.observer.on_mmio_write_32(addr, value);
            }

            return Ok(());
        }

        Err(BusError::unmapped(addr))
    }

    #[inline(always)]
    pub fn write_32(&mut self, addr: usize, value: u32) -> Result<(), BusError> {
        self.write_32_impl::<true>(addr, value)
    }

    /// Write 32-bit to memory/MMIO without notifying the observer (e.g. for breakpoint patch).
    #[inline(always)]
    pub fn write_32_no_observer(&mut self, addr: usize, value: u32) -> Result<(), BusError> {
        self.write_32_impl::<false>(addr, value)
    }

    /// Write 32-bit with byte mask. Reads current value (no observer), merges in masked bytes, writes once.
    #[inline(always)]
    pub fn write_32_masked(&mut self, addr: usize, data: u32, wstrb: u32) -> Result<(), BusError> {
        let old = self.read_32_impl::<false>(addr).unwrap_or(0);
        self.write_32(addr, merge_masked_32(old, data, wstrb))
    }

    /// Write 64-bit with byte mask. RAM: read-modify-write, one store. Device:
    /// folded to the device's `access_width`; a strobed byte outside the device
    /// window is `unmapped`.
    #[inline(always)]
    pub fn write_64_masked(&mut self, addr: usize, data: u64, wstrb: u32) -> Result<(), BusError> {
        if let Some(old) = self.memory.read_64(addr) {
            return self.write_64(addr, merge_masked_64(old, data, wstrb));
        }

        if let Some((base, dev)) = self.find_device_at(addr) {
            let off = addr - base;
            if dev.access_width() >= 64 && off + 8 <= dev.size() {
                let old = dev.read_64(off).unwrap_or(0);
                dev.write_64(off, merge_masked_64(old, data, wstrb))?;
            } else {
                // Narrow device: one read-modify-write per 32-bit group the
                // strobes hit; groups outside the window are an error.
                if wstrb & 0x0F != 0 {
                    if off + 4 > dev.size() {
                        return Err(BusError::unmapped(addr));
                    }
                    let old = dev.read_32(off).unwrap_or(0);
                    dev.write_32(off, merge_masked_32(old, data as u32, wstrb & 0x0F))?;
                }
                if wstrb & 0xF0 != 0 {
                    if off + 8 > dev.size() {
                        return Err(BusError::unmapped(addr + 4));
                    }
                    let old = dev.read_32(off + 4).unwrap_or(0);
                    dev.write_32(
                        off + 4,
                        merge_masked_32(old, (data >> 32) as u32, (wstrb >> 4) & 0x0F),
                    )?;
                }
            }
            if O::ENABLED {
                self.observer.on_mmio_write_64(addr, data);
            }
            return Ok(());
        }

        Err(BusError::unmapped(addr))
    }

    /// Read one XLEN-wide bus word; the width follows `W` (`u32`/`u64`) at compile time.
    #[inline(always)]
    pub fn read_word<W: BusWord>(&mut self, addr: usize) -> Result<W, BusError> {
        W::read_bus(self, addr)
    }

    /// Masked write of one XLEN-wide bus word; the width follows `W` at compile time.
    #[inline(always)]
    pub fn write_word_masked<W: BusWord>(
        &mut self,
        addr: usize,
        data: W,
        wstrb: u32,
    ) -> Result<(), BusError> {
        W::write_bus_masked(self, addr, data, wstrb)
    }

    /// Fast path: write to RAM (dcache hit). See `write_8_fast`.
    #[inline(always)]
    pub fn write_64_fast(&mut self, addr: usize, value: u64) -> Option<()> {
        let hit = self.memory.write_64_hit(addr, value);
        if hit.is_some() && O::ENABLED {
            self.observer.on_mem_write_64(addr, value);
        }
        hit
    }

    /// Slow path: full lookup with detailed error.
    #[inline(never)]
    pub fn write_64_slow_err(&mut self, addr: usize, value: u64) -> Result<(), BusError> {
        self.write_64_impl::<true>(addr, value)
    }

    #[inline(always)]
    pub(crate) fn write_64_impl<const NOTIFY_OBSERVER: bool>(
        &mut self,
        addr: usize,
        value: u64,
    ) -> Result<(), BusError> {
        if self.memory.write_64(addr, value).is_some() {
            if O::ENABLED && NOTIFY_OBSERVER {
                self.observer.on_mem_write_64(addr, value);
            }

            return Ok(());
        }

        if let Some(d) = self.find_device_mut(addr..addr + 8) {
            d.1.write_64(addr - d.0, value)?;

            if O::ENABLED && NOTIFY_OBSERVER {
                self.observer.on_mmio_write_64(addr, value);
            }

            return Ok(());
        }

        Err(BusError::unmapped(addr))
    }

    #[inline(always)]
    pub fn write_64(&mut self, addr: usize, value: u64) -> Result<(), BusError> {
        self.write_64_impl::<true>(addr, value)
    }

    /// Fast path: write to RAM (dcache hit). See `write_8_fast`.
    #[inline(always)]
    pub fn write_128_fast(&mut self, addr: usize, value: u128) -> Option<()> {
        let hit = self.memory.write_128_hit(addr, value);
        if hit.is_some() && O::ENABLED {
            self.observer.on_mem_write_128(addr, value);
        }
        hit
    }

    /// Slow path: full lookup with detailed error.
    #[inline(never)]
    pub fn write_128_slow_err(&mut self, addr: usize, value: u128) -> Result<(), BusError> {
        self.write_128_impl::<true>(addr, value)
    }

    #[inline(always)]
    pub(crate) fn write_128_impl<const NOTIFY_OBSERVER: bool>(
        &mut self,
        addr: usize,
        value: u128,
    ) -> Result<(), BusError> {
        if self.memory.write_128(addr, value).is_some() {
            if O::ENABLED && NOTIFY_OBSERVER {
                self.observer.on_mem_write_128(addr, value);
            }

            return Ok(());
        }

        if let Some(d) = self.find_device_mut(addr..addr + 16) {
            d.1.write_128(addr - d.0, value)?;

            if O::ENABLED && NOTIFY_OBSERVER {
                self.observer.on_mmio_write_128(addr, value);
            }

            return Ok(());
        }

        Err(BusError::unmapped(addr))
    }

    #[inline(always)]
    pub fn write_128(&mut self, addr: usize, value: u128) -> Result<(), BusError> {
        self.write_128_impl::<true>(addr, value)
    }

    #[inline(always)]
    pub fn write_bytes(&mut self, addr: usize, buf: &[u8]) -> Result<(), BusError> {
        if self.memory.write_bytes(addr, buf).is_some() {
            return Ok(());
        }

        Err(BusError::unmapped(addr))
    }
}
