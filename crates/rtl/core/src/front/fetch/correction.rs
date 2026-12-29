use super::FetchIo;
use crate::{
    BpuConfig, Predecode,
    front::{history, jump},
    signals::Flush,
};
use nzea::Value;

pub(super) struct Correction<'a> {
    pending: Option<Flush<'a>>,
    trigger: Value<'a>,
    pub block: Value<'a>,
    pub squash: Value<'a>,
    pub restart: Value<'a>,
}

impl<'a> Correction<'a> {
    pub(super) fn new(cfg: BpuConfig, io: FetchIo<'a>, valid: Value<'a>) -> Self {
        let c = io.clock.circuit();
        let zero = c.uint(0, 1);
        let ty = io.out.bits.next_pc.ty();
        let pending = match (cfg.staged, cfg.predecode, cfg.early_restart) {
            (false, Predecode::Off, _) => None,
            (_, _, true) => Some(Flush {
                valid: c.wire(nzea::Type::Bool),
                next_pc: c.wire(ty),
            }),
            _ => Some(Flush {
                valid: c.reg_init_named("predecodeRedirect", zero),
                next_pc: c.reg(ty),
            }),
        };
        let block = pending.map_or(zero, |p| p.valid);
        // Early correction stops requests while the instruction itself waits for decode.
        let (trigger, squash, restart) = if cfg.early_restart {
            (valid, zero, block & io.out.ready)
        } else {
            (io.out.fire(), block, block)
        };
        Self {
            pending,
            trigger,
            block,
            squash,
            restart,
        }
    }

    pub(super) fn select(&self, step: Value<'a>) -> Value<'a> {
        self.pending.map_or(step, |p| p.valid.mux(p.next_pc, step))
    }

    pub(super) fn resolve(&self, fix: Flush<'a>, saved: Value<'a>) -> Value<'a> {
        let Some(pending) = self.pending else {
            return saved;
        };
        pending.valid.connect(self.trigger & fix.valid);
        pending.next_pc.connect(fix.next_pc);
        fix.valid.mux(fix.next_pc, saved)
    }
}

pub(super) fn choose<'a>(
    cfg: BpuConfig,
    io: FetchIo<'a>,
    response: history::Response<'a>,
) -> Flush<'a> {
    let branch = Flush {
        valid: response.change,
        next_pc: response.target,
    };
    if cfg.predecode == Predecode::Off {
        return branch;
    }
    let word = io.out.bits;
    let (valid, next_pc) = jump::predecode(
        word.pc.circuit().current_domain(),
        cfg.predecode,
        word.inst,
        word.pc,
        response.predicted,
        io.out.fire(),
        io.redirect.valid,
    );
    if !cfg.staged {
        return Flush { valid, next_pc };
    }
    let conditional = word.inst.bits(6, 0).eq_uint(0x63);
    Flush {
        valid: valid | branch.valid,
        next_pc: conditional.mux(branch.next_pc, next_pc),
    }
}
