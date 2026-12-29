use super::{BpuConfig, fetch::FetchIo, predict::BpuIo};
use nzea::{
    Domain,
    Type::{Bool, UInt},
    Value, prefix_add, sum_matches, when,
};

pub(super) struct Response<'a> {
    pub space: Value<'a>,
    pub predicted: Value<'a>,
    pub change: Value<'a>,
    pub target: Value<'a>,
}

#[nzea::named]
pub(super) fn track<'a>(
    domain: Domain<'a>,
    cfg: BpuConfig,
    ibuf_depth: u32,
    io: FetchIo<'a>,
    bpu: BpuIo<'a>,
    restart: Value<'a>,
    saved: Value<'a>,
) -> Response<'a> {
    let c = domain.circuit();
    let zero = c.uint(0, 1);
    let one = c.uint(1, 1);
    let out = io.out;
    let pc = out.bits.pc;
    let width = pc.width();
    let fall = (pc + c.uint(4, width)).bits(width - 1, 0);
    let mut response = Response {
        space: one,
        predicted: if cfg.predecode != super::Predecode::Off {
            !sum_matches("predictedFall", pc, c.uint(4, width), saved, 0)
        } else {
            saved.neq(fall)
        },
        change: zero,
        target: fall,
    };
    let size = cfg.direction.evidence_bits();
    if size == 0 {
        train(cfg, ibuf_depth, io, bpu, zero, zero);
        return response;
    }
    let request = io.ibus.req.fire();
    let accept = out.fire();
    let depth = cfg.snapshots;
    let n = depth.ilog2();
    let head = domain.reg_init(c.uint(0, n));
    let tail = domain.reg_init(c.uint(0, n));
    let full = domain.reg_init(zero);
    let next = (tail + one).bits(n - 1, 0);
    response.space = if cfg.staged && depth > 2 {
        !full
    } else {
        !full | accept
    };
    when!(request => {
        tail.connect(next);
        when!(!accept => full.connect(next.eq(head)));
    });
    when!(accept => {
        head.connect((head + one).bits(n - 1, 0));
        when!(!request => full.connect(zero));
    });
    when!(restart => {
        head.connect(c.uint(0, n));
        tail.connect(c.uint(0, n));
        full.connect(zero);
    });
    let inst = out.bits.inst;
    let branch = inst.bits(6, 0).eq_uint(0x63);
    let (snapshot, prediction) = if cfg.staged {
        // The tagged answer can arrive with the response, or before it if memory stalls.
        let arriving = domain.reg_next_init(zero, request & !restart);
        let slot = domain.reg_next(tail);
        let mut result = bpu.late_taken.cat(bpu.evidence);
        if cfg.early_restart {
            let fast = domain
                .reg_next(bpu.pred_next_pc)
                .neq(domain.reg_next(bpu.fall_through));
            result = fast.cat(result);
            if cfg.ahead {
                result = (fast ^ bpu.late_taken).cat(result);
            }
        }
        let snapshots = domain.reg(result.ty().vector(depth));
        when!(arriving => snapshots.at(slot).connect(result));
        let selected = (arriving & slot.eq(head)).mux(result, snapshots.at(head));
        if cfg.early_restart {
            response.predicted = selected.bit(size + 1);
        }
        let offset = inst
            .bit(31)
            .as_sint()
            .pad(width - 12)
            .as_uint()
            .cat(inst.bit(7))
            .cat(inst.bits(30, 25))
            .cat(inst.bits(11, 8))
            .cat(zero);
        let target = prefix_add("branchTarget", pc, offset, zero).0;
        let distinct = offset.neq_uint(4);
        let direction = selected.bit(size) & distinct;
        if cfg.early_restart && cfg.ahead {
            response.change = branch & distinct.mux(selected.bit(size + 2), response.predicted);
            response.target = response.predicted.mux(fall, target);
        } else {
            response.change = branch & (direction ^ response.predicted);
            response.target = direction.mux(target, fall);
        }
        (selected.bits(size - 1, 0), direction)
    } else {
        let snapshots = domain.reg(UInt(size).vector(depth));
        when!(request => snapshots.at(tail).connect(bpu.evidence));
        (snapshots.at(head), response.predicted)
    };
    train(cfg, ibuf_depth, io, bpu, snapshot, prediction);
    response
}

#[nzea::named]
pub(super) fn train<'a>(
    cfg: BpuConfig,
    ibuf_depth: u32,
    io: FetchIo<'a>,
    bpu: BpuIo<'a>,
    snapshot: Value<'a>,
    prediction: Value<'a>,
) {
    let c = io.clock.circuit();
    let domain = c.current_domain();
    let zero = c.uint(0, 1);
    let h = cfg.direction.history_bits();
    if h == 0 {
        bpu.training.connect(zero);
        bpu.speculative_history.connect(zero);
        return;
    }
    let accept = io.out.fire();
    let branch = io.out.bits.inst.bits(6, 0).eq_uint(0x63);
    let flush = io.redirect.valid;
    let decoded = if ibuf_depth == 0 {
        domain.reg_enable(snapshot, accept)
    } else {
        super::buffer::ring(
            "decodedEvidence",
            (ibuf_depth + 2).next_power_of_two(),
            flush,
            snapshot,
            accept,
            io.issued,
        )
    };
    let executing = domain.reg_enable(decoded, io.issued);
    bpu.training.connect(domain.reg_next(executing));
    if cfg.speculative {
        let append =
            |past: Value<'a>, valid: Value<'a>, bit| valid.mux(past.cat(bit).bits(h - 1, 0), past);
        let resolved = domain.reg_init(c.uint(0, h));
        let confirmed = append(
            resolved,
            io.feedback.resolution.valid,
            io.feedback.resolution.bits,
        );
        resolved.connect(confirmed);
        if ibuf_depth != 0 {
            let speculative = domain.reg_init(c.uint(0, h));
            let next = flush.mux(confirmed, append(speculative, accept & branch, prediction));
            speculative.connect(next);
            bpu.speculative_history
                .connect(if cfg.staged { speculative } else { next });
            return;
        }
        let held = domain.reg_init(zero);
        let taken = domain.reg(Bool);
        when!(io.issued | flush => held.connect(zero));
        when!(accept => {
            held.connect(branch);
            taken.connect(prediction);
        });
        let keep = held & !flush;
        let push = accept & branch;
        // Rebuild from EX and the two younger slots rather than shifting again during a stall.
        let history = if cfg.staged {
            let decoded = append(
                resolved,
                domain.reg_next_init(zero, keep),
                domain.reg_next(taken),
            );
            append(decoded, domain.reg_next_init(zero, push), taken)
        } else {
            append(append(confirmed, keep, taken), push, prediction)
        };
        bpu.speculative_history.connect(history);
    } else {
        bpu.speculative_history.connect(c.uint(0, h));
    }
}
