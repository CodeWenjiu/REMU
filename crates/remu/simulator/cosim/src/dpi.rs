//! DPI-C bus/commit entry points: **width-typed**, one channel per ISA word.
//!
//! The RTL calls `bus_read` / `bus_write` / `commit_trace`; the C bridge in
//! `cosim_wrapper.cpp` (compiled per model, `-DCOSIM_XLEN=32|64`) forwards
//! same-width through the callback table that [`COSIM_DPI_OPS`] is copied into
//! after `dlopen`. Everything is typed by
//! the ISA's machine word `W` (`u32` or `u64`): [`CommitMsg<W>`] and the
//! [`CosimDpi<W>`] methods carry `W` directly, so an RV32 run never touches a
//! 64-bit value and vice versa.

use remu_isa::isa::IsaDef;
use remu_simulator::replay::Input;
use remu_simulator::{SimulatorCore, SimulatorPolicy};
use remu_state::StatePolicy;
use remu_state::bus::{BusError, BusWord};

use crate::ffi::CosimIsa;

/// Commit info from RTL; pushed by commit_trace DPI, applied after step drains.
/// Every payload field is the ISA word; the two addresses are register indices.
#[derive(Clone, Copy, Debug)]
pub struct CommitMsg<W: BusWord> {
    pub(crate) next_pc: W,
    pub(crate) csr_valid: bool,
    pub(crate) csr_addr: u16,
    pub(crate) csr_data: W,
    pub(crate) gpr_addr: u8,
    pub(crate) gpr_data: W,
    /// True if the memory access targets an MMIO device.
    pub(crate) is_mmio: bool,
}

/// The DPI boundary for one ISA word width. `--isa` selects a single ISA per
/// run, so at most one instance is live in one width channel.
pub trait CosimDpi<W: BusWord> {
    /// Read one XLEN-wide bus word at `addr`.
    fn dpi_read(&mut self, addr: usize) -> W;
    /// Masked write of one XLEN-wide bus word; `wstrb` bit i enables byte i.
    fn dpi_write(&mut self, addr: usize, data: W, wstrb: u32);
    fn dpi_fp_trace(&mut self, pc: u32, inst: u32, meta: u32, data: u32);
    fn dpi_commit_trace(&mut self, msg: CommitMsg<W>);
    /// Level bitmap of the device-driven interrupt lines as the RTL sees them.
    fn dpi_irq_lines(&mut self, bits: u32);
    /// Trap CSRs, reported in the cycle of the trap's commit (`is_mret` = false)
    /// or of the `mret`'s commit (`is_mret` = true).
    fn dpi_trap_state(&mut self, mepc: W, mcause: W, mstatus: W, is_mret: bool);
}

impl<P, const IS_DUT: bool, W> CosimDpi<W> for crate::SimulatorCosim<P, IS_DUT>
where
    P: SimulatorPolicy + 'static,
    P::ISA: CosimIsa + IsaDef<XLEN = W>,
    W: BusWord,
{
    #[inline(always)]
    fn dpi_read(&mut self, addr: usize) -> W {
        let device = self.events.is_some() && self.state_mut().bus.is_device(addr);
        if device
            && let Some(log) = &mut self.events
            && log.replaying()
        {
            return W::from_u64(log.observe(self.cycle_count, Input::Read { addr, data: 0 }));
        }
        match self.state_mut().bus.read_word::<W>(addr) {
            Ok(v) => {
                if device && let Some(log) = &mut self.events {
                    log.observe(
                        self.cycle_count,
                        Input::Read {
                            addr,
                            data: v.to_u64(),
                        },
                    );
                }
                v
            }
            Err(e) => {
                // A read the bus rejects (unmapped, unsupported width) must fail
                // the run instead of reading as zero; `step_once` reports it.
                self.set_pending_bus_error(e);
                W::default()
            }
        }
    }

    #[inline(always)]
    fn dpi_write(&mut self, addr: usize, data: W, wstrb: u32) {
        match self
            .state_mut()
            .bus
            .write_word_masked::<W>(addr, data, wstrb)
        {
            Ok(()) => {}
            Err(BusError::ProgramExit(ec)) => self.set_pending_exit_code(ec),
            Err(e) => self.set_pending_bus_error(e),
        }
    }

    fn dpi_commit_trace(&mut self, msg: CommitMsg<W>) {
        self.push_commit_impl(msg);
    }

    fn dpi_fp_trace(&mut self, pc: u32, inst: u32, meta: u32, data: u32) {
        self.note_fp_trace(pc, inst, meta, data);
    }

    fn dpi_irq_lines(&mut self, bits: u32) {
        self.note_irq_lines(bits);
    }

    fn dpi_trap_state(&mut self, mepc: W, mcause: W, mstatus: W, is_mret: bool) {
        self.note_trap_state(mepc.to_u32(), mcause.to_u32(), mstatus.to_u32(), is_mret);
    }
}

/// Width-selected DPI channel: where the live instance pointer for one machine
/// word width lives. Implemented for the two bus words only, so a width that is
/// neither 32 nor 64 bits cannot reach the DPI boundary.
pub trait DpiChannel: BusWord {
    fn set(inst: *mut dyn CosimDpi<Self>);
    /// `None` before `set` and after `clear`; the exported shims are only called
    /// while a model is running, but they tolerate the empty channel.
    fn get() -> Option<*mut dyn CosimDpi<Self>>;
    fn clear();
}

static mut COSIM32: Option<*mut dyn CosimDpi<u32>> = None;
static mut COSIM64: Option<*mut dyn CosimDpi<u64>> = None;

impl DpiChannel for u32 {
    #[inline(always)]
    fn set(inst: *mut dyn CosimDpi<u32>) {
        unsafe { COSIM32 = Some(inst) }
    }
    #[inline(always)]
    fn get() -> Option<*mut dyn CosimDpi<u32>> {
        unsafe { COSIM32 }
    }
    #[inline(always)]
    fn clear() {
        unsafe { COSIM32 = None }
    }
}

impl DpiChannel for u64 {
    #[inline(always)]
    fn set(inst: *mut dyn CosimDpi<u64>) {
        unsafe { COSIM64 = Some(inst) }
    }
    #[inline(always)]
    fn get() -> Option<*mut dyn CosimDpi<u64>> {
        unsafe { COSIM64 }
    }
    #[inline(always)]
    fn clear() {
        unsafe { COSIM64 = None }
    }
}

/// The ISA word of a policy (`u32`/`u64`): the type a DPI channel is keyed by.
type WordOf<P> = <<P as StatePolicy>::ISA as IsaDef>::XLEN;

/// Install the live instance into its XLEN channel.
///
/// The instance pointer is only moved in `new`/`init`; `step_once` re-installs
/// it because the initial address (`Node::new`'s local) goes stale once the
/// simulator is moved into the harness's node list.
pub(crate) fn set_cosim<P, const IS_DUT: bool>(cosim: *mut crate::SimulatorCosim<P, IS_DUT>)
where
    P: SimulatorPolicy + 'static,
    P::ISA: CosimIsa,
{
    <WordOf<P> as DpiChannel>::set(cosim as *mut dyn CosimDpi<WordOf<P>>);
}

pub(crate) fn clear_cosim<P, const IS_DUT: bool>()
where
    P: SimulatorPolicy + 'static,
    P::ISA: CosimIsa,
{
    <WordOf<P> as DpiChannel>::clear();
}

// ── DPI callback table ──
//
// The shared object has no undefined host symbols: after `dlopen` the loader
// copies this table into the model (`cosim_set_dpi_ops`), so no `--dynamic-list`
// or `-rdynamic` is needed in the final executable. One entry per width; the
// RTL's DPI shim selects the matching width, so an RV32 run never touches a
// 64-bit value and vice versa.

/// The DPI entry points, as seen by `cosim_wrapper.cpp` (must match `CosimDpiOps`
/// there field for field).
#[repr(C)]
pub(crate) struct CosimDpiOps {
    pub(crate) read32: extern "C" fn(addr: u32, rdata: *mut u32),
    pub(crate) write32: extern "C" fn(addr: u32, data: u32, wstrb: u32),
    pub(crate) commit32: extern "C" fn(
        next_pc: u32,
        csr_valid: u8,
        csr_addr: u32,
        csr_data: u32,
        gpr_addr: u32,
        gpr_data: u32,
        is_mmio: u8,
    ),
    pub(crate) read64: extern "C" fn(addr: u64, rdata: *mut u64),
    pub(crate) write64: extern "C" fn(addr: u64, data: u64, wstrb: u32),
    pub(crate) commit64: extern "C" fn(
        next_pc: u64,
        csr_valid: u8,
        csr_addr: u32,
        csr_data: u64,
        gpr_addr: u32,
        gpr_data: u64,
        is_mmio: u8,
    ),
    pub(crate) irq_lines: extern "C" fn(bits: u32),
    pub(crate) trap32: extern "C" fn(mepc: u32, mcause: u32, mstatus: u32, is_mret: u8),
    pub(crate) fp_trace: extern "C" fn(u32, u32, u32, u32),
    pub(crate) trap64: extern "C" fn(mepc: u64, mcause: u64, mstatus: u64, is_mret: u8),
}

pub(crate) static COSIM_DPI_OPS: CosimDpiOps = CosimDpiOps {
    read32: dpi_read32,
    write32: dpi_write32,
    commit32: dpi_commit32,
    read64: dpi_read64,
    write64: dpi_write64,
    commit64: dpi_commit64,
    irq_lines: dpi_irq_lines,
    trap32: dpi_trap32,
    fp_trace: dpi_fp_trace,
    trap64: dpi_trap64,
};

extern "C" fn dpi_read32(addr: u32, rdata: *mut u32) {
    let val = <u32 as DpiChannel>::get()
        .map(|p| unsafe { (*p).dpi_read(addr as usize) })
        .unwrap_or_default();
    unsafe {
        *rdata = val;
    }
}

extern "C" fn dpi_write32(addr: u32, wdata: u32, wstrb: u32) {
    if let Some(p) = <u32 as DpiChannel>::get() {
        unsafe { (*p).dpi_write(addr as usize, wdata, wstrb) };
    }
}

#[allow(clippy::too_many_arguments)]
extern "C" fn dpi_commit32(
    next_pc: u32,
    csr_valid: u8,
    csr_addr: u32,
    csr_data: u32,
    gpr_addr: u32,
    gpr_data: u32,
    is_mmio: u8,
) {
    unsafe {
        if let Some(p) = <u32 as DpiChannel>::get() {
            (*p).dpi_commit_trace(CommitMsg {
                next_pc,
                csr_valid: csr_valid != 0,
                csr_addr: csr_addr as u16,
                csr_data,
                gpr_addr: gpr_addr as u8,
                gpr_data,
                is_mmio: is_mmio != 0,
            });
        }
    }
}

extern "C" fn dpi_read64(addr: u64, rdata: *mut u64) {
    let val = <u64 as DpiChannel>::get()
        .map(|p| unsafe { (*p).dpi_read(addr as usize) })
        .unwrap_or_default();
    unsafe {
        *rdata = val;
    }
}

extern "C" fn dpi_write64(addr: u64, wdata: u64, wstrb: u32) {
    if let Some(p) = <u64 as DpiChannel>::get() {
        unsafe { (*p).dpi_write(addr as usize, wdata, wstrb) };
    }
}

#[allow(clippy::too_many_arguments)]
extern "C" fn dpi_commit64(
    next_pc: u64,
    csr_valid: u8,
    csr_addr: u32,
    csr_data: u64,
    gpr_addr: u32,
    gpr_data: u64,
    is_mmio: u8,
) {
    unsafe {
        if let Some(p) = <u64 as DpiChannel>::get() {
            (*p).dpi_commit_trace(CommitMsg {
                next_pc,
                csr_valid: csr_valid != 0,
                csr_addr: csr_addr as u16,
                csr_data,
                gpr_addr: gpr_addr as u8,
                gpr_data,
                is_mmio: is_mmio != 0,
            });
        }
    }
}

/// The irq bitmap is 32 bits wide for either XLEN, so dispatch to whichever
/// width channel is live.
extern "C" fn dpi_irq_lines(bits: u32) {
    unsafe {
        if let Some(p) = <u32 as DpiChannel>::get() {
            (*p).dpi_irq_lines(bits);
        } else if let Some(p) = <u64 as DpiChannel>::get() {
            (*p).dpi_irq_lines(bits);
        }
    }
}

extern "C" fn dpi_trap32(mepc: u32, mcause: u32, mstatus: u32, is_mret: u8) {
    if let Some(p) = <u32 as DpiChannel>::get() {
        unsafe { (*p).dpi_trap_state(mepc, mcause, mstatus, is_mret != 0) };
    }
}

extern "C" fn dpi_trap64(mepc: u64, mcause: u64, mstatus: u64, is_mret: u8) {
    if let Some(p) = <u64 as DpiChannel>::get() {
        unsafe { (*p).dpi_trap_state(mepc, mcause, mstatus, is_mret != 0) };
    }
}

extern "C" fn dpi_fp_trace(pc: u32, inst: u32, meta: u32, data: u32) {
    if let Some(p) = <u32 as DpiChannel>::get() {
        // Safety: the RV32 channel is registered exclusively for the current model evaluation.
        unsafe { (*p).dpi_fp_trace(pc, inst, meta, data) };
    }
}
