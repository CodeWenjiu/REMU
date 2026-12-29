//! RISC-V SYSTEM opcode: ECALL, EBREAK, MRET, CSR read/write (CSRRW, CSRRS, ...).
//!
//! `ecall` takes a machine trap per the privileged spec (see [`UNKNOWN::trap`]);
//! `ebreak` is reported to the context (the simulator's breakpoint policy);
//! `mret` returns from an M-mode trap.

use remu_isa::isa::reg::{Csr as CsrKind, Mcause, PrivMode, RegAccess};
use remu_isa::{WordOps, Xlen};

use crate::riscv::{DecodedInst, Inst, csr, funct3, opcode::UNKNOWN, rd, rs1};

#[allow(dead_code)]
pub(crate) const OPCODE: u32 = 0b111_0011;
#[allow(dead_code)]
pub(crate) const INSTRUCTION_MIX: u32 = 20;

mod func3 {
    pub(super) const PRIV: u32 = 0b000; // ECALL, EBREAK
    pub(super) const CSRRW: u32 = 0b001;
    pub(super) const CSRRS: u32 = 0b010;
    pub(super) const CSRRC: u32 = 0b011;
    pub(super) const CSRRWI: u32 = 0b101;
    pub(super) const CSRRSI: u32 = 0b110;
    pub(super) const CSRRCI: u32 = 0b111;
}

/// imm[11:0] for PRIV (funct3=0): inst[31:20]. 0 = ecall, 1 = ebreak.
#[inline(always)]
fn imm_priv(inst: u32) -> u32 {
    (inst >> 20) & 0xFFF
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum SystemInst {
    Ecall,
    Ebreak,
    Mret,
    Sret,
    Csrrw,
    Csrrs,
    Csrrc,
    Csrrwi,
    Csrrsi,
    Csrrci,
}

#[inline(always)]
pub(crate) fn decode<P: remu_state::StatePolicy>(inst: u32) -> DecodedInst {
    let f3 = funct3(inst);
    let sys = match f3 {
        func3::PRIV => match imm_priv(inst) {
            0 => SystemInst::Ecall,
            1 => SystemInst::Ebreak,
            0x302 => SystemInst::Mret,
            0x102 => SystemInst::Sret,
            _ => return DecodedInst::default(),
        },
        func3::CSRRW => SystemInst::Csrrw,
        func3::CSRRS => SystemInst::Csrrs,
        func3::CSRRC => SystemInst::Csrrc,
        func3::CSRRWI => SystemInst::Csrrwi,
        func3::CSRRSI => SystemInst::Csrrsi,
        func3::CSRRCI => SystemInst::Csrrci,
        _ => return DecodedInst::default(),
    };
    let csr_addr = csr(inst);
    DecodedInst {
        rd: rd(inst),
        rs1: rs1(inst),
        rs2: 0,
        imm: csr_addr,
        inst: Inst::System(sys),
    }
}

/// Vector CSR write changed architectural state (excludes read-only `vlenb`).
#[inline(always)]
fn csr_write_dirties_vector_state(k: CsrKind, old: u32, new: u32) -> bool {
    old != new
        && matches!(
            k,
            CsrKind::Vstart
                | CsrKind::Vxsat
                | CsrKind::Vxrm
                | CsrKind::Vcsr
                | CsrKind::Vl
                | CsrKind::Vtype
        )
}

/// Cause CSRs keep the interrupt flag at bit 31 in the 32-bit CSR model; on
/// RV64 the architectural flag is bit 63. Convert at the guest boundary.
#[inline(always)]
fn cause_guest_read<P: remu_state::StatePolicy>(k: CsrKind, value: u32) -> u64 {
    let wide = <<P::ISA as remu_isa::isa::IsaDef>::XLEN as Xlen>::BITS == 64
        && matches!(k, CsrKind::Mcause | CsrKind::Scause);
    if wide {
        (u64::from(value) & 0x7FFF_FFFF) | (u64::from(value >> 31) << 63)
    } else {
        u64::from(value)
    }
}

#[inline(always)]
fn cause_guest_write<P: remu_state::StatePolicy>(k: CsrKind, value: u64) -> u32 {
    let wide = <<P::ISA as remu_isa::isa::IsaDef>::XLEN as Xlen>::BITS == 64
        && matches!(k, CsrKind::Mcause | CsrKind::Scause);
    if wide {
        (value as u32 & 0x7FFF_FFFF) | (((value >> 63) as u32) << 31)
    } else {
        value as u32
    }
}

#[inline(always)]
fn do_csr<P: remu_state::StatePolicy>(
    ctx: &mut impl crate::ExecuteContext<P>,
    decoded: &DecodedInst,
    k: CsrKind,
    old_val: u32,
    new_val: u32,
    pc: <P::ISA as remu_isa::isa::IsaDef>::XLEN,
) -> Result<<P::ISA as remu_isa::isa::IsaDef>::XLEN, remu_state::StateError> {
    ctx.state_mut().reg.csr.write(k, new_val);
    ctx.write_gpr(
        decoded.rd,
        <<P as remu_state::StatePolicy>::ISA as remu_isa::isa::IsaDef>::XLEN::from_u64(
            cause_guest_read::<P>(k, old_val),
        ),
    );
    if csr_write_dirties_vector_state(k, old_val, new_val) {
        ctx.state_mut().reg.csr.set_mstatus_vs_dirty();
    }
    Ok(pc.wrapping_add(
        <<P as remu_state::StatePolicy>::ISA as remu_isa::isa::IsaDef>::XLEN::from_u64(4),
    ))
}

#[inline(always)]
pub(crate) fn execute<P: remu_state::StatePolicy, C: crate::ExecuteContext<P>>(
    ctx: &mut C,
    decoded: &DecodedInst,
    pc: <P::ISA as remu_isa::isa::IsaDef>::XLEN,
) -> Result<<P::ISA as remu_isa::isa::IsaDef>::XLEN, remu_state::StateError> {
    let Inst::System(sys) = decoded.inst else {
        unreachable!()
    };
    // `ecall` routes by privilege: U traps into the S-mode kernel (`stvec`),
    // S traps into the M-mode firmware (`mtvec`); `ebreak` is reported to the
    // context (breakpoint policy); the CSR arms only need the state borrow.
    let csr_inst = match sys {
        SystemInst::Ecall => {
            let state = ctx.state_mut();
            match state.reg.csr.priv_mode() {
                PrivMode::User => {
                    return Ok(UNKNOWN::trap_s(ctx, pc, Mcause::EnvCallFromU));
                }
                PrivMode::Supervisor => {
                    return Ok(UNKNOWN::trap(ctx, pc, Mcause::EnvCallFromS));
                }
                PrivMode::Machine => {
                    return Ok(UNKNOWN::trap(ctx, pc, Mcause::EnvCallFromM));
                }
            }
        }
        SystemInst::Ebreak => return ctx.on_ebreak(pc),
        SystemInst::Mret => {
            let state = ctx.state_mut();
            let new_pc = state.reg.csr.mepc;
            state.reg.csr.mstatus_apply_mret();
            return Ok(
                <<P as remu_state::StatePolicy>::ISA as remu_isa::isa::IsaDef>::XLEN::from_u64(
                    new_pc as u64,
                ),
            );
        }
        SystemInst::Sret => {
            let state = ctx.state_mut();
            let new_pc = state.reg.csr.sepc;
            state.reg.csr.sstatus_apply_sret();
            return Ok(
                <<P as remu_state::StatePolicy>::ISA as remu_isa::isa::IsaDef>::XLEN::from_u64(
                    new_pc as u64,
                ),
            );
        }
        csr_inst => csr_inst,
    };
    let state = ctx.state_mut();
    let csr_imm = (decoded.imm & 0xFFF) as u16;
    let k = match CsrKind::from_repr(csr_imm) {
        Some(k) => k,
        None => {
            return Err(remu_state::StateError::UnimplementedCsr {
                pc: pc.to_u32(),
                csr_addr: csr_imm,
                imm_raw: decoded.imm,
            });
        }
    };
    if k.illegal_when_vs_off() && state.reg.csr.mstatus_vs_off() {
        return Ok(UNKNOWN::trap_illegal_instruction(ctx, pc));
    }
    let old = state.reg.read_csr(k);
    let rs1_raw = state.reg.gpr.raw_read(decoded.rs1.into()).to_u64();
    let new_val = match csr_inst {
        SystemInst::Csrrw => cause_guest_write::<P>(k, rs1_raw),
        SystemInst::Csrrs => old | cause_guest_write::<P>(k, rs1_raw),
        SystemInst::Csrrc => old & !cause_guest_write::<P>(k, rs1_raw),
        SystemInst::Csrrwi => decoded.rs1 as u32,
        SystemInst::Csrrsi => old | (decoded.rs1 as u32),
        SystemInst::Csrrci => old & !(decoded.rs1 as u32),
        SystemInst::Ecall | SystemInst::Ebreak | SystemInst::Mret | SystemInst::Sret => {
            unreachable!()
        }
    };
    do_csr(ctx, decoded, k, old, new_val, pc)
}
