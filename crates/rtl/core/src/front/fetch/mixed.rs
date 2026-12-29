use super::{FetchIo, correction::Correction, requests::Word};
use crate::{
    CoreConfig, Predecode,
    front::{history, jump, predict::Bpu, reset_pc},
    signals::Flush,
};
use nzea::{Generator, Type::UInt, Value, link, when};

pub(super) struct Steering<'a> {
    pub redirect: Flush<'a>,
    pub block: Value<'a>,
    squash: Value<'a>,
}

#[nzea::named]
pub(super) fn align<'a>(cfg: CoreConfig, io: FetchIo<'a>, word: Word<'a>) -> Steering<'a> {
    let c = word.pc.circuit();
    let out = io.out;
    let pc = c.reg_init(reset_pc(c, cfg));
    let pending = c.reg_init(c.uint(0, 1));
    let carry = c.reg(UInt(16));
    let upper = word.inst.bits(31, 16);
    let lower = word.inst.bits(15, 0);
    let low = pending.mux(carry, pc.bit(1).mux(upper, lower));
    let high = pending.mux(lower, upper);
    let compressed = low.bits(1, 0).neq_uint(3);
    let buffered = pending & compressed;
    let partial = !pending & pc.bit(1) & !compressed;
    let fall = crate::pc::advance(
        cfg.policy.implementation.pc_step,
        "sequential",
        pc,
        Some(compressed),
    );
    let available = (buffered | (word.valid & !partial)) & !io.redirect.valid;
    let next = c.wire(pc.ty());
    let steer = predict(cfg, io, low, next, fall, available);
    link! {
        out.valid := available & !steer.squash;
        out.bits.pc := pc;
        out.bits.inst := compressed.mux(crate::rvc::expand(low, cfg), high.cat(low));
        out.bits.is_rvc := compressed;
    }

    let redirect = steer.redirect;
    let step = redirect
        .valid
        .mux(redirect.next_pc, out.fire().mux(fall, pc));
    next.connect(io.redirect.valid.mux(io.redirect.next_pc, step));
    pc.connect(next);

    let clear = io.redirect.valid | redirect.valid;
    io.ibus
        .resp
        .ready
        .connect(!word.valid | clear | (!buffered & (partial | out.ready)));
    when! {
        clear => pending.connect(pending.zero()),
        word.accepted => {
            carry.connect(upper);
            // The next instruction starts in the high half after +2 from low or +4 from high.
            pending.connect(pc.bit(1) ^ compressed);
        }
        out.fire() => pending.connect(pending.zero()),
    }
    steer
}

#[nzea::named]
fn predict<'a>(
    cfg: CoreConfig,
    io: FetchIo<'a>,
    low: Value<'a>,
    next: Value<'a>,
    fall: Value<'a>,
    available: Value<'a>,
) -> Steering<'a> {
    let c = fall.circuit();
    let domain = c.current_domain();
    let out = io.out;
    let bits = out.bits;
    let zero = c.uint(0, 1);
    let Some(geometry) = cfg.policy.frontend.bpu else {
        link! {
            bits.next_pc := fall;
            bits.pht_count := c.uint(0, 2);
        }
        return Steering {
            redirect: Flush {
                valid: zero,
                next_pc: fall,
            },
            block: zero,
            squash: zero,
        };
    };
    let bpu = Bpu(cfg, geometry).instantiate(c);
    link! {
        bpu.lookup_pc := next;
        bpu.fall_through := fall;
        bpu.advance := out.fire();
        bpu.update := io.feedback.bp_update;
        bpu.ras_clear := io.ras_clear;
    }

    // Training can change the answer while the same instruction waits for the IBuf.
    let stalled = out.valid & !out.ready;
    let held = domain.reg_next_init(zero, stalled);
    let freeze = |value| held.mux(domain.reg_enable(value, stalled & !held), value);
    // Only instructions that reach the BRU can recover from a stale target.
    let control = crate::rvc::can_redirect(low, cfg.isa.xlen);
    let predicted = control & freeze(bpu.pred_next_pc.neq(fall));
    let target = freeze(bpu.pred_next_pc);
    let saved = control.mux(target, fall);
    let correction = Correction::new(geometry, io, available);
    let next_pc = if geometry.predecode == Predecode::Off {
        saved
    } else {
        let (valid, next_pc) = jump::predecode(
            geometry.predecode,
            bits.inst,
            bits.pc,
            Some(bits.is_rvc),
            predicted,
            out.fire(),
            io.redirect.valid,
        );
        correction.resolve(Flush { valid, next_pc }, saved)
    };
    link! {
        bits.next_pc := next_pc;
        bits.pht_count := freeze(bpu.pred_count);
    }
    history::train(
        geometry,
        cfg.policy.frontend.buffer.depth(),
        io,
        bpu,
        freeze(bpu.evidence),
        predicted,
    );
    Steering {
        redirect: Flush {
            valid: (out.fire() & predicted) | correction.restart,
            next_pc: correction.select(target),
        },
        block: correction.block,
        squash: correction.squash,
    }
}
