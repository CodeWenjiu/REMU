use super::{CsrRead, MiddleIo, Writeback};
use crate::{
    fp::{self, FpIssueIo},
    signals::{Decoded, Offer},
};
use nzea::{
    Domain, Interface,
    Type::{Bool, UInt},
    Value, link, mux_1h, mux_tree, when,
};
use rtl_common::stat::stats;

struct Gpr<'a> {
    data: Value<'a>,
    ready: Value<'a>,
    bypass: Option<Bypass<'a>>,
}

struct Bypass<'a> {
    slot_hit: Value<'a>,
    slot_data: Value<'a>,
    queued_hit: Value<'a>,
    queued_data: Value<'a>,
}

impl<'a> Gpr<'a> {
    fn place(&self, reads: Value<'a>, local: Value<'a>) -> Value<'a> {
        let Some(bypass) = &self.bypass else {
            return local;
        };
        let fallback = (reads & bypass.queued_hit).mux(bypass.queued_data, local);
        (reads & bypass.slot_hit).mux(bypass.slot_data, fallback)
    }
}

#[nzea::named]
fn registers<'a>(
    domain: Domain<'a>,
    io: MiddleIo<'a>,
    wb: Writeback<'a>,
    idis: Decoded<'a>,
    advance: Value<'a>,
    offer_count: u32,
    execute_bypass: bool,
) -> [Gpr<'a>; 2] {
    let c = domain.circuit();
    let rd = wb.bits.rd_index;
    let data = wb.bits.data;
    let write = wb.valid & rd.or_reduce();
    let incoming = io.decoded.bits;
    let offers = io.backend.forward.arf_offers;
    let slot = Offer::bind(offers.index(0));
    let queued: Vec<_> = (1..offer_count)
        .map(|i| Offer::bind(offers.index(i)))
        .collect();
    let commit_armed = io.backend.forward.commit_armed;

    // Keep reset off the RAMs. A simultaneous commit still sets its row's validity.
    let written: [_; 32] = std::array::from_fn(|i| {
        if i == 0 {
            return c.uint(0, 1);
        }
        let bit = domain.reg_named(&format!("written{i}"), Bool);
        bit.connect((io.reset_n & bit) | (write & rd.eq_uint(i as u64)));
        bit
    });

    [
        ("rs1_index", idis.rs1_index, incoming.rs1_index),
        ("rs2_index", idis.rs2_index, incoming.rs2_index),
    ]
    .map(|(field, index, next)| {
        let commit_hit = write & rd.eq(index);
        let _scope = c.name_scope(field);
        let present = domain.reg(Bool);
        let arriving = (io.reset_n & mux_tree(next, &written)) | (write & rd.eq(next));
        let held = (io.reset_n & present) | commit_hit;
        present.connect(advance.mux(arriving, held));
        let ram = domain.mem(&format!("{field}Ram"), 32, UInt(data.width()));
        ram.writer.write(rd, data, write);
        let stored = ram.reader.read(index, c.uint(1, 1));
        let file = present.mux(stored, data.zero());

        let hit = |offer: Offer<'a>| offer.valid & offer.index.eq(index);
        let slot_hit = hit(slot);
        let matches: Vec<_> = queued.iter().map(|offer| hit(*offer)).collect();
        let mut blocked = commit_hit & !commit_armed;
        let data = commit_hit.mux(data, file);
        if !execute_bypass {
            let busy = matches
                .into_iter()
                .fold(slot_hit | blocked, |busy, hit| busy | hit);
            return Gpr {
                data,
                ready: !busy,
                bypass: None,
            };
        }
        for (offer, matched) in queued.iter().zip(matches.iter()) {
            blocked = blocked | (*matched & !offer.armed);
        }
        // The execute slot shadows all older hazards; queue matches form a one-hot column.
        let select = matches
            .iter()
            .rev()
            .copied()
            .reduce(|high, low| high.cat(low))
            .unwrap();
        let values: Vec<_> = queued.iter().map(|offer| offer.data).collect();
        Gpr {
            data,
            ready: slot_hit.mux(slot.armed, !blocked),
            bypass: Some(Bypass {
                slot_hit,
                slot_data: slot.data,
                queued_hit: select.or_reduce(),
                queued_data: mux_1h(select, &values).dont_touch(&format!("{field}Queued")),
            }),
        }
    })
}

#[nzea::named]
pub(super) fn assemble<'a>(
    domain: Domain<'a>,
    io: MiddleIo<'a>,
    wb: Writeback<'a>,
    idis: Decoded<'a>,
    (valid, advance): (Value<'a>, Value<'a>),
    csr: CsrRead<'a>,
    policy: crate::CorePolicy,
) -> Value<'a> {
    let c = domain.circuit();
    let nzea::Type::Vector(_, offer_count) = io.backend.forward.arf_offers.ty() else {
        unreachable!("forward offers must be a vector")
    };
    let moved = io.backend.moved.bits;
    let moved_ready = io.backend.moved.ready;
    let execute_bypass = policy.backend.bypass == crate::BypassLevel::Execute;
    let [rs1, rs2] = registers(domain, io, wb, idis, advance, offer_count, execute_bypass);
    moved.pc.connect(idis.pc);
    moved.next_pc.connect(idis.next_pc);
    moved.pht_count.connect(idis.pht_count);
    moved.backend.connect(idis.backend);
    moved.op.connect(idis.op);
    moved.rd_index.connect(idis.rd_index);
    let base = idis.rs1_index;
    let link = base.eq_uint(1) | base.eq_uint(5);
    moved.jalr_pop.connect(link & base.neq(idis.rd_index));

    let forms = idis.srcs;
    let [_, rr, ri, imm_zero, pc_imm, store, branch, rs1_csr, imm_csr] =
        std::array::from_fn(|i| forms.bit(i as u32));
    let rs2_c = store | branch;
    let rs1_a = rr | ri | rs2_c | rs1_csr;
    let csr_b = rs1_csr | imm_csr;
    let imm = idis.imm;
    let zero = imm.zero();
    let a =
        rs1_a.mux(rs1.data, zero) | (imm_zero | imm_csr).mux(imm, zero) | pc_imm.mux(idis.pc, zero);
    let offers = io.backend.forward.csr_offers;
    let matches_csr = |offer: Offer<'a>| offer.index.eq(idis.csr_code);
    let csr_value = if policy.backend.cq_depth == 0 {
        let slot = Offer::bind(offers.index(0));
        (slot.armed & matches_csr(slot)).mux(slot.data, csr.data)
    } else {
        csr.data
    };
    let b =
        rr.mux(rs2.data, zero) | (ri | pc_imm | rs2_c).mux(imm, zero) | csr_b.mux(csr_value, zero);
    let src_a = rs1.place(rs1_a, a);
    let src_b = rs2.place(rr, b);
    let src_c = rs2.place(rs2_c, rs2_c.mux(rs2.data, zero));
    moved
        .csr_type
        .connect(csr_b.mux(idis.csr_code, c.uint(0, 3)));

    // With a shared CSR sideband even an armed writer of a different CSR interlocks.
    let commit_blocks = csr.commit_hit & !io.backend.forward.commit_armed;
    let csr_busy = (0..offer_count).fold(commit_blocks, |busy, i| {
        let offer = Offer::bind(offers.index(i));
        let blocks = if policy.backend.cq_depth == 0 {
            matches_csr(offer) & !offer.armed
        } else if policy.backend.per_entry_csr {
            matches_csr(offer)
        } else {
            c.uint(1, 1)
        };
        busy | (offer.valid & blocks)
    });
    let operands_ready = !(rs1_a & !rs1.ready) & !((rr | rs2_c) & !rs2.ready) & !(csr_b & csr_busy);
    let operands_ready = if rtl_common::stat::active() {
        operands_ready.dont_touch("operandsReady")
    } else {
        operands_ready
    };

    let (permitted, sources) = if let Some(fp_ctx) = csr.fp {
        let fp_inst = FpIssueIo::instantiate_named(
            c,
            "fp",
            &fp::define(c, policy.implementation.pipelined_fpu),
        );
        let commit = wb.valid;
        let width = fp::OUTSTANDING_BITS;
        let outstanding = domain.reg_init(c.uint(0, width));
        let zero_count = c.uint(0, width);
        let one = c.uint(1, width);
        let drained = !outstanding.or_reduce();
        let offer_busy = (0..offer_count).fold(c.uint(0, 1), |busy, i| {
            busy | Offer::bind(offers.index(i)).valid
        });
        link! {
            fp_inst.flush := csr.flush_valid;
            fp_inst.valid := valid;
            fp_inst.drained := drained;
            fp_inst.csr_busy := offer_busy;
            fp_inst.commit := commit;
            fp_inst.enabled := csr.fp_enabled.expect("floating-point status");
            fp_inst.outstanding := outstanding;
            fp_inst.op := idis.fp_op.expect("floating-point operation");
            fp_inst.inst := idis.fp_inst.expect("floating-point instruction");
            fp_inst.rs1 := rs1.data;
            fp_inst.csr_source := src_a;
            fp_inst.wb := wb.bits.data;
        }
        let ready = moved_ready & operands_ready & fp_inst.ready;
        let issued = valid & ready;
        fp_inst.issue.connect(issued);
        when! {
            csr.flush_valid => outstanding.connect(zero_count),
            issued & !commit => outstanding.connect((outstanding + one).bits(width - 1, 0)),
            commit & !issued => outstanding.connect((outstanding - one).bits(width - 1, 0)),
        }
        fp_ctx.dirty.connect(fp_inst.dirty);
        fp_ctx.fault.connect(fp_inst.illegal);
        if let Some(trace) = io.fp_trace {
            trace.valid.connect(fp_inst.trace_valid);
            let bits = trace.bits;
            bits.write.connect(fp_inst.trace_write);
            bits.rd.connect(fp_inst.trace_rd);
            bits.data.connect(wb.bits.data);
            bits.fcsr.connect(fp_inst.trace_csr);
            bits.dirty.connect(fp_inst.dirty);
        }
        (
            ready,
            [
                fp_inst.compute.mux(fp_inst.value, src_a),
                fp_inst.csr.mux(fp_inst.old_csr, src_b),
                fp_inst.store.mux(fp_inst.store_data, src_c),
            ],
        )
    } else {
        (moved_ready & operands_ready, [src_a, src_b, src_c])
    };

    stats! {
        core.middle.throughput("Retire throughput") {
            operand_wait("cycles a payload waits for its own operands") =>
                valid & moved_ready & !operands_ready,
            #[when(csr.fp.is_some())]
            fp_wait("cycles the FP issue gate blocks a payload with ready operands") =>
                valid & moved_ready & operands_ready & !permitted,
        }
    }
    let src = moved.src;
    src.index(0).connect(sources[0]);
    src.index(1).connect(sources[1]);
    src.index(2).connect(sources[2]);
    permitted
}
