use super::{BpuConfig, fetch::FetchIo, predict::BpuIo, reg_next, reg_next_init};
use nzea::{
    Decoupled, Domain,
    Type::{Bool, UInt},
    Value, prefix_add,
};

pub(super) struct Response<'a> {
    pub space: Value<'a>,
    pub predicted: Value<'a>,
    pub change: Value<'a>,
    pub target: Value<'a>,
}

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
    let out = Decoupled::bind(io.out);
    let pc = out.bits.field("pc");
    let width = pc.width();
    let fall = (pc + c.uint(4, width)).bits(width - 1, 0);
    let mut response = Response {
        space: one,
        predicted: saved.neq(fall),
        change: zero,
        target: fall,
    };
    let h = cfg.direction.history_bits();
    let size = cfg.direction.evidence_bits();
    if size == 0 {
        bpu.training.connect(zero);
        bpu.speculative_history.connect(zero);
        return response;
    }
    let request = Decoupled::bind(io.ibus.field("req")).fire();
    let accept = out.fire();
    let depth = cfg.snapshots;
    let n = depth.ilog2();
    let head = domain.reg_init("snapHead", c.uint(0, n));
    let tail = domain.reg_init("snapTail", c.uint(0, n));
    let full = domain.reg_init("snapFull", zero);
    let next = (tail + one).bits(n - 1, 0);
    response.space = if cfg.staged && depth > 2 {
        !full
    } else {
        !full | accept
    };
    c.when(request, || {
        tail.connect(next);
        c.when(!accept, || full.connect(next.eq(head)));
    });
    c.when(accept, || {
        head.connect((head + one).bits(n - 1, 0));
        c.when(!request, || full.connect(zero));
    });
    c.when(restart, || {
        head.connect(c.uint(0, n));
        tail.connect(c.uint(0, n));
        full.connect(zero);
    });
    let inst = out.bits.field("inst");
    let branch = inst.bits(6, 0).eq(c.uint(0x63, 7));
    let (snapshot, prediction) = if cfg.staged {
        // The tagged answer can arrive with the response, or before it if memory stalls.
        let arriving = reg_next_init(domain, "arriving", zero, request & !restart);
        let slot = reg_next(domain, "slot", tail);
        let mut result = bpu.late_taken.cat(bpu.evidence);
        if cfg.early_restart {
            let fast = reg_next(domain, "fastNext", bpu.pred_next_pc).neq(reg_next(
                domain,
                "fastFall",
                bpu.fall_through,
            ));
            result = fast.cat(result);
            if cfg.ahead {
                result = (fast ^ bpu.late_taken).cat(result);
            }
        }
        let snapshots = domain.reg("snapshots", result.ty().vector(depth));
        c.when(arriving, || snapshots.at(slot).connect(result));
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
        let target = prefix_add(c, "branchTarget", pc, offset, zero).0;
        let distinct = offset.neq(c.uint(4, width));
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
        let snapshots = domain.reg("snapshots", UInt(size).vector(depth));
        c.when(request, || snapshots.at(tail).connect(bpu.evidence));
        (snapshots.at(head), response.predicted)
    };
    let flush = io.redirect.field("valid");
    let decoded = if ibuf_depth == 0 {
        domain.reg_enable("decodedEvidence", snapshot, accept)
    } else {
        super::ring(
            domain,
            "decodedEvidence",
            (ibuf_depth + 2).next_power_of_two(),
            flush,
            snapshot,
            accept,
            io.issued,
        )
    };
    let executing = domain.reg_enable("executingEvidence", decoded, io.issued);
    bpu.training
        .connect(reg_next(domain, "training", executing));
    if cfg.speculative {
        let append =
            |past: Value<'a>, valid: Value<'a>, bit| valid.mux(past.cat(bit).bits(h - 1, 0), past);
        let resolved = domain.reg_init("resolved", c.uint(0, h));
        let confirmed = append(
            resolved,
            io.resolution.field("valid"),
            io.resolution.field("bits"),
        );
        resolved.connect(confirmed);
        if ibuf_depth != 0 {
            let speculative = domain.reg_init("speculative", c.uint(0, h));
            let next = flush.mux(confirmed, append(speculative, accept & branch, prediction));
            speculative.connect(next);
            bpu.speculative_history
                .connect(if cfg.staged { speculative } else { next });
            return response;
        }
        let held = domain.reg_init("heldBranch", zero);
        let taken = domain.reg("heldTaken", Bool);
        c.when(io.issued | flush, || held.connect(zero));
        c.when(accept, || {
            held.connect(branch);
            taken.connect(prediction);
        });
        let keep = held & !flush;
        let push = accept & branch;
        // Rebuild from EX and the two younger slots rather than shifting again during a stall.
        let history = if cfg.staged {
            let decoded = append(
                resolved,
                reg_next_init(domain, "keep", zero, keep),
                reg_next(domain, "taken", taken),
            );
            append(decoded, reg_next_init(domain, "push", zero, push), taken)
        } else {
            append(append(confirmed, keep, taken), push, prediction)
        };
        bpu.speculative_history.connect(history);
    } else {
        bpu.speculative_history.connect(c.uint(0, h));
    }
    response
}
