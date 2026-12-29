use super::UNKNOWN;
use crate::riscv::{funct3, funct7, imm_i, imm_s, opcode, rd, rs1, rs2};
use crate::simulator_trait::Observer;
use remu_isa::isa::IsaDef;
use remu_isa::isa::reg::{FpState, RegAccess};
use remu_isa::{WordOps, Xlen};
use remu_simulator::FpTrace;
use remu_state::{StateError, StatePolicy};
use softfloat_sys as sf;

const SIGN: u32 = 1 << 31;
const QNAN: u32 = 0x7fc00000;

fn classify(a: u32) -> u32 {
    let category = match (a & !SIGN, a & SIGN != 0) {
        (0x7f800000, true) => 0,
        (0x7f800000, false) => 7,
        (0x7f800001..=0x7fbfffff, _) => 8,
        (0x7fc00000.., _) => 9,
        (0, true) => 3,
        (0, false) => 4,
        (1..=0x7fffff, true) => 2,
        (1..=0x7fffff, false) => 5,
        (_, true) => 1,
        (_, false) => 6,
    };
    1 << category
}

fn min_max(a: u32, b: u32, max: bool) -> u32 {
    let nan = |x: u32| x & !SIGN > 0x7f800000;
    let key = |x: u32| if x & SIGN != 0 { !x } else { x ^ SIGN };
    match (nan(a), nan(b)) {
        (true, true) => QNAN,
        (true, false) => b,
        (false, true) => a,
        _ if (key(a) < key(b)) ^ max => a,
        _ => b,
    }
}

enum Dest {
    Fpr(u32),
    Gpr(u32),
    Store,
}

fn compute(i: u32, x: u32, a: u32, b: u32, c: u32, frm: u8) -> Option<(Dest, u8)> {
    use Dest::{Fpr, Gpr};
    let op = opcode(i);
    let f = funct7(i);
    let mode = funct3(i);
    let rm = if mode == 7 { frm } else { mode as u8 };
    if (op != 0x53 || matches!(f, 0 | 4 | 8 | 12 | 44 | 96 | 104)) && rm > 4 {
        return None;
    }
    let val = |v| sf::float32_t { v };
    // Safety: SoftFloat uses thread-local mode and flags. All operands are raw binary32 values.
    unsafe {
        sf::softfloat_roundingMode_write_helper(rm.min(4));
        sf::softfloat_detectTininess_write_helper(sf::softfloat_tininess_afterRounding);
        sf::softfloat_exceptionFlags_write_helper(0);
        let dest = if op != 0x53 {
            if f & 3 != 0 {
                return None;
            }
            let lhs = if op & 8 != 0 { a ^ SIGN } else { a };
            let add = if matches!(op, 0x47 | 0x4f) {
                c ^ SIGN
            } else {
                c
            };
            Fpr(sf::f32_mulAdd(val(lhs), val(b), val(add)).v)
        } else {
            match (f, mode, rs2(i)) {
                (0, _, _) => Fpr(sf::f32_add(val(a), val(b)).v),
                (4, _, _) => Fpr(sf::f32_sub(val(a), val(b)).v),
                (8, _, _) => Fpr(sf::f32_mul(val(a), val(b)).v),
                (12, _, _) => Fpr(sf::f32_div(val(a), val(b)).v),
                (44, _, 0) => Fpr(sf::f32_sqrt(val(a)).v),
                (16, 0, _) => Fpr((a & !SIGN) | (b & SIGN)),
                (16, 1, _) => Fpr((a & !SIGN) | (!b & SIGN)),
                (16, 2, _) => Fpr(a ^ (b & SIGN)),
                (20, 0 | 1, _) => {
                    let invalid = sf::f32_isSignalingNaN(val(a)) || sf::f32_isSignalingNaN(val(b));
                    return Some((Fpr(min_max(a, b, mode == 1)), (invalid as u8) << 4));
                }
                (80, 0, _) => Gpr(sf::f32_le(val(a), val(b)) as u32),
                (80, 1, _) => Gpr(sf::f32_lt(val(a), val(b)) as u32),
                (80, 2, _) => Gpr(sf::f32_eq(val(a), val(b)) as u32),
                (96, _, 0) => Gpr(sf::f32_to_i32(val(a), rm, true) as u32),
                (96, _, 1) => Gpr(sf::f32_to_ui32(val(a), rm, true) as u32),
                (104, _, 0) => Fpr(sf::i32_to_f32(x as i32).v),
                (104, _, 1) => Fpr(sf::ui32_to_f32(x).v),
                (112, 0, 0) => Gpr(a),
                (112, 1, 0) => Gpr(classify(a)),
                (120, 0, 0) => Fpr(x),
                _ => return None,
            }
        };
        Some((dest, sf::softfloat_exceptionFlags_read_helper()))
    }
}

pub(crate) fn execute<P: StatePolicy, C: crate::ExecuteContext<P>>(
    ctx: &mut C,
    i: u32,
    pc: <P::ISA as IsaDef>::XLEN,
) -> Result<<P::ISA as IsaDef>::XLEN, StateError> {
    let state = ctx.state_mut();
    let x = state.reg.gpr.raw_read(rs1(i) as usize).to_u32();
    let fp = state.reg.fpr.bank_mut();
    let a = fp.raw_read(rs1(i) as usize);
    let b = fp.raw_read(rs2(i) as usize);
    let mut dirty = false;
    let result = if state.reg.csr.mstatus & 0x6000 == 0 {
        None
    } else {
        match opcode(i) {
            7 => Some((
                Dest::Fpr(state.bus.read_32(x.wrapping_add(imm_i(i)) as usize)?),
                0,
            )),
            0x27 => {
                state.bus.write_32(x.wrapping_add(imm_s(i)) as usize, b)?;
                Some((Dest::Store, 0))
            }
            0x73 => {
                let (mask, shift) = match i >> 20 {
                    1 => (31, 0),
                    2 => (7, 5),
                    _ => (255, 0),
                };
                let old = (fp.fcsr >> shift) & mask;
                let mode = funct3(i);
                let src = if mode >= 4 { rs1(i) } else { x as u8 };
                let new = match mode & 3 {
                    1 => src,
                    2 => old | src,
                    _ => old & !src,
                };
                dirty = mode & 3 == 1 || rs1(i) != 0;
                fp.fcsr = (fp.fcsr & !(mask << shift)) | ((new & mask) << shift);
                Some((Dest::Gpr(old.into()), 0))
            }
            _ => compute(i, x, a, b, fp.raw_read((i >> 27) as usize), fp.fcsr >> 5),
        }
    };
    let Some((dest, flags)) = result else {
        return Ok(UNKNOWN::trap_illegal_instruction(ctx, pc));
    };
    let write = match dest {
        Dest::Fpr(v) => {
            fp.raw_write(rd(i) as usize, v);
            Some((rd(i), v))
        }
        Dest::Gpr(_) | Dest::Store => None,
    };
    dirty |= write.is_some() || flags != 0;
    fp.fcsr |= flags;
    if dirty {
        state.reg.csr.set_mstatus_fs_dirty();
    }
    if let Dest::Gpr(v) = dest {
        ctx.write_gpr(rd(i), <P::ISA as IsaDef>::XLEN::from_u64(v.into()));
    }
    ctx.observer().fp(FpTrace { write, dirty });
    Ok(pc.wrapping_add(<P::ISA as IsaDef>::XLEN::from_u64(4)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary32_bits_and_flags() {
        let op = |f: u32, rm: u32, a, b| compute((f << 25) | (rm << 12) | 0x53, 0, a, b, 0, 0);
        assert!(matches!(
            op(0, 0, 0x7f800001, 0),
            Some((Dest::Fpr(QNAN), 16))
        ));
        assert!(matches!(
            op(16, 0, 0x7f800001, SIGN),
            Some((Dest::Fpr(0xff800001), 0))
        ));
        assert!(matches!(op(20, 0, 0, SIGN), Some((Dest::Fpr(SIGN), 0))));
        assert!(matches!(op(20, 1, 0, SIGN), Some((Dest::Fpr(0), 0))));
        assert!(matches!(op(20, 0, 0x7f800001, 0), Some((Dest::Fpr(0), 16))));
        assert!(matches!(op(96, 4, 0x40200000, 0), Some((Dest::Gpr(3), 1))));
        assert!(matches!(op(96, 0, 0x40200000, 0), Some((Dest::Gpr(2), 1))));
        assert!(op(0, 5, 0, 0).is_none());
        assert!(compute(0x7053, 0, 0, 0, 0, 7).is_none());
        assert_eq!(classify(0x80000001), 1 << 2);
        assert_eq!(classify(0x7fc00000), 1 << 9);
    }
}
