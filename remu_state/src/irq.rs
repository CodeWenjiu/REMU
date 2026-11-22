//! CPU-side interrupt handling: the single place that decides whether a pending
//! line is deliverable, which one wins, and how the trap is entered.
//!
//! Everything else (which devices exist, when they are sampled, how a trap is
//! routed on the bus) stays outside. Adding a new interrupt source means raising
//! a `mip` bit from a device, not touching this file.

use remu_isa::isa::IsaDef;
use remu_isa::isa::reg::PrivMode;
use remu_isa::isa::reg::irq;
use remu_isa::isa::v::VConfig;
use remu_isa::{WordOps, Xlen};

use crate::reg::riscv::Csr;
use crate::{State, StatePolicy};

/// Machine-level lines currently deliverable in this privilege mode.
///
/// Per the privileged spec a machine interrupt is enabled when `prv < M`, and
/// only gated by `mstatus.MIE` while running in M itself. Delegation
/// (`mideleg`) is not modelled yet, so only machine lines can be delivered.
#[inline(always)]
fn enabled_mask<C: VConfig>(csr: &Csr<C>) -> u32 {
    let machine_enabled = match csr.priv_mode() {
        PrivMode::Machine => csr.mstatus_mie(),
        _ => true,
    };
    if machine_enabled { irq::MACHINE } else { 0 }
}

/// Fixed priority: external > software > timer.
#[inline(always)]
fn select(bits: u32) -> Option<u32> {
    const PRIORITY: [u32; 3] = [irq::MEIP, irq::MSIP, irq::MTIP];
    PRIORITY.into_iter().find(|&bit| bits & bit != 0)
}

/// Enter an M-mode trap and return the (direct or vectored) `mtvec` target.
#[inline(always)]
fn enter<C: VConfig>(csr: &mut Csr<C>, pc: u32, cause: u32) -> u32 {
    csr.mepc = pc;
    csr.mcause = cause;
    csr.mtval = 0;
    csr.mstatus_apply_trap_entry();
    let base = csr.mtvec_base();
    if csr.mtvec & 0b11 == 1 {
        base.wrapping_add(4 * (cause & 0x7FFF_FFFF))
    } else {
        base
    }
}

/// Decide and enter the trap using only CSR state; returns the target PC.
#[inline(always)]
pub(crate) fn take_pending<C: VConfig>(csr: &mut Csr<C>, pc: u32) -> Option<u32> {
    let bits = (csr.mip | csr.device_irq) & csr.mie & enabled_mask(csr);
    let bit = select(bits)?;
    let cause = remu_isa::isa::reg::irq_cause(bit)?.to_u32();
    Some(enter(csr, pc, cause))
}

impl<P: StatePolicy> State<P> {
    /// Latch the device-driven interrupt lines sampled at this boundary.
    #[inline(always)]
    pub fn irq_sample(&mut self, device_bits: u32) {
        self.reg.csr.device_irq = device_bits;
    }

    /// Device lines as of the last sample; this is what difftest injects into a
    /// reference model that has no devices of its own.
    #[inline(always)]
    pub fn irq_device_bits(&self) -> u32 {
        self.reg.csr.device_irq
    }

    /// Pending lines: software-writable `mip` bits plus the device lines.
    #[inline(always)]
    pub fn irq_pending(&self) -> u32 {
        self.reg.csr.mip | self.reg.csr.device_irq
    }

    /// Take the highest-priority enabled interrupt, if any, and return the trap
    /// target PC.
    ///
    /// Must be called at an instruction boundary: `pc` is the address of the
    /// instruction that would execute next, and becomes `mepc`.
    #[inline(always)]
    pub fn take_pending_irq(
        &mut self,
        pc: <P::ISA as IsaDef>::XLEN,
    ) -> Option<<P::ISA as IsaDef>::XLEN> {
        let target = take_pending(&mut self.reg.csr, pc.to_u32())?;
        Some(<P::ISA as IsaDef>::XLEN::from_u64(u64::from(target)))
    }
}

#[cfg(test)]
mod tests {
    use remu_isa::isa::reg::Csr as CsrKind;
    use remu_isa::isa::reg::Mcause;
    use remu_isa::isa::v::NoV;

    use super::*;

    const BASE: u32 = 0x8000_0100;

    fn csr() -> Csr<NoV> {
        let mut csr = Csr::<NoV>::default();
        csr.mtvec = BASE;
        csr.mie = irq::MTIP;
        // The reset value has MIE = 0 (interrupts off in M mode).
        csr.set_mstatus_mie(true);
        csr
    }

    #[test]
    fn timer_interrupt_enters_direct_mtvec() {
        let mut csr = csr();
        csr.device_irq = irq::MTIP;

        let target = take_pending(&mut csr, 0x8000_2000).expect("timer interrupt");

        assert_eq!(target, BASE);
        assert_eq!(csr.mcause, Mcause::MachineTimerInterrupt.to_u32());
        assert_eq!(csr.mepc, 0x8000_2000);
        assert_eq!(csr.mstatus_mpp(), 3, "traps from M record MPP = M");
        assert!(!csr.mstatus_mie(), "MIE is cleared on entry");
        assert!(csr.mstatus_mpie(), "MPIE takes the old MIE");
    }

    #[test]
    fn masked_line_stays_pending() {
        let mut csr = csr();
        csr.mie = 0;
        csr.device_irq = irq::MTIP;

        assert_eq!(take_pending(&mut csr, 0x1000), None);
        assert_eq!(csr.read(CsrKind::Mip), irq::MTIP, "still visible in mip");
    }

    #[test]
    fn mstatus_mie_gates_only_in_machine_mode() {
        let mut csr = csr();
        csr.device_irq = irq::MTIP;
        csr.set_mstatus_mie(false);

        assert_eq!(take_pending(&mut csr, 0x1000), None);

        csr.priv_mode = PrivMode::Supervisor;
        assert_eq!(take_pending(&mut csr, 0x1000), Some(BASE));
    }

    #[test]
    fn vectored_mtvec_offsets_by_cause() {
        let mut csr = csr();
        csr.mtvec = BASE | 1;
        csr.device_irq = irq::MTIP;

        // base + 4 * 7
        assert_eq!(take_pending(&mut csr, 0), Some(BASE + 28));
    }

    #[test]
    fn priority_external_over_software_over_timer() {
        for (lines, expected) in [
            (irq::MTIP, Mcause::MachineTimerInterrupt),
            (irq::MTIP | irq::MSIP, Mcause::MachineSoftwareInterrupt),
            (
                irq::MTIP | irq::MSIP | irq::MEIP,
                Mcause::MachineExternalInterrupt,
            ),
        ] {
            let mut csr = csr();
            csr.mie = irq::MACHINE;
            csr.device_irq = lines;

            assert!(take_pending(&mut csr, 0).is_some());
            assert_eq!(csr.mcause, expected.to_u32());
        }
    }

    #[test]
    fn mip_merges_device_lines_and_ignores_software_clears() {
        let mut csr = csr();
        csr.device_irq = irq::MTIP;

        assert_eq!(csr.read(CsrKind::Mip) & irq::MTIP, irq::MTIP);

        csr.write(CsrKind::Mip, 0);
        assert_eq!(
            csr.read(CsrKind::Mip) & irq::MTIP,
            irq::MTIP,
            "a device line cannot be cleared through mip"
        );

        csr.write(CsrKind::Mip, irq::SSIP);
        assert_eq!(csr.read(CsrKind::Mip) & irq::SSIP, irq::SSIP);
    }
}
