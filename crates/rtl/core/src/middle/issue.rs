use super::{CsrRead, MiddleIo, Writeback};
use crate::fp::{self, FpIssueIo};
use nzea::{
    Domain,
    Type::{Bool, UInt},
    Value, mux_1h, mux_tree,
};

struct Gpr<'a> {
    data: Value<'a>,
    ready: Value<'a>,
    slot_hit: Value<'a>,
    slot_data: Value<'a>,
    queued_hit: Value<'a>,
    queued_data: Value<'a>,
}

impl<'a> Gpr<'a> {
    fn place(&self, reads: Value<'a>, local: Value<'a>) -> Value<'a> {
        let fallback = (reads & self.queued_hit).mux(self.queued_data, local);
        (reads & self.slot_hit).mux(self.slot_data, fallback)
    }
}

fn registers<'a>(
    domain: Domain<'a>,
    io: MiddleIo<'a>,
    wb: Writeback<'a>,
    idis: Value<'a>,
    advance: Value<'a>,
    offer_count: u32,
) -> [Gpr<'a>; 2] {
    let c = domain.circuit();
    let rd = wb.bits.field("rd_index");
    let data = wb.bits.field("data");
    let write = wb.valid & rd.or_reduce();
    let incoming = io.decoded.field("bits");
    let offers = io.forward.field("arf_offers");
    let slot = offers.index(0);
    let queued: Vec<_> = (1..offer_count).map(|i| offers.index(i)).collect();
    let commit_armed = io.forward.field("commit_armed");

    // Keep reset off the RAMs. A simultaneous commit still sets its row's validity.
    let written: [_; 32] = std::array::from_fn(|i| {
        if i == 0 {
            return c.uint(0, 1);
        }
        let bit = domain.reg(&format!("written{i}"), Bool);
        bit.connect((io.reset_n & bit) | (write & rd.eq(c.uint(i as u64, 5))));
        bit
    });

    ["rs1_index", "rs2_index"].map(|field| {
        let index = idis.field(field);
        let next = incoming.field(field);
        let commit_hit = write & rd.eq(index);
        let present = domain.reg(&format!("{field}Present"), Bool);
        let arriving = (io.reset_n & mux_tree(next, &written)) | (write & rd.eq(next));
        let held = (io.reset_n & present) | commit_hit;
        present.connect(advance.mux(arriving, held));
        let ram = domain.mem(&format!("{field}Ram"), 32, UInt(data.width()));
        ram.writer.write(rd, data, write);
        let stored = ram.reader.read(index, c.uint(1, 1));
        let file = present.mux(stored, c.uint(0, data.width()));

        let hit = |offer: Value<'a>| offer.field("valid") & offer.field("index").eq(index);
        let slot_hit = hit(slot);
        let matches: Vec<_> = queued.iter().map(|offer| hit(*offer)).collect();
        let mut blocked = commit_hit & !commit_armed;
        for (offer, matched) in queued.iter().zip(matches.iter()) {
            blocked = blocked | (*matched & !offer.field("armed"));
        }
        // The execute slot shadows all older hazards; queue matches form a one-hot column.
        let select = matches
            .iter()
            .rev()
            .copied()
            .reduce(|high, low| high.cat(low))
            .unwrap();
        let values: Vec<_> = queued.iter().map(|offer| offer.field("data")).collect();
        Gpr {
            data: commit_hit.mux(data, file),
            ready: slot_hit.mux(slot.field("armed"), !blocked),
            slot_hit,
            slot_data: slot.field("data"),
            queued_hit: select.or_reduce(),
            queued_data: mux_1h(c, select, &values).dont_touch(&format!("{field}Queued")),
        }
    })
}

pub(super) fn assemble<'a>(
    domain: Domain<'a>,
    io: MiddleIo<'a>,
    wb: Writeback<'a>,
    idis: Value<'a>,
    (valid, advance): (Value<'a>, Value<'a>),
    csr: CsrRead<'a>,
    policy: crate::CorePolicy,
) -> Value<'a> {
    let c = domain.circuit();
    let nzea::Type::Vector(_, offer_count) = io.forward.field("arf_offers").ty() else {
        unreachable!("forward offers must be a vector")
    };
    let moved = io.moved.field("bits");
    let moved_ready = io.moved.field("ready");
    let [rs1, rs2] = registers(domain, io, wb, idis, advance, offer_count);
    for field in ["pc", "next_pc", "pht_count", "backend", "op", "rd_index"] {
        moved.field(field).connect(idis.field(field));
    }
    let base = idis.field("rs1_index");
    let link = base.eq(c.uint(1, 5)) | base.eq(c.uint(5, 5));
    moved
        .field("jalr_pop")
        .connect(link & base.neq(idis.field("rd_index")));

    let forms = idis.field("srcs");
    let [_, rr, ri, imm_zero, pc_imm, store, branch, rs1_csr, imm_csr] =
        std::array::from_fn(|i| forms.bit(i as u32));
    let rs2_c = store | branch;
    let rs1_a = rr | ri | rs2_c | rs1_csr;
    let csr_b = rs1_csr | imm_csr;
    let imm = idis.field("imm");
    let zero = c.uint(0, imm.width());
    let a = rs1_a.mux(rs1.data, zero)
        | (imm_zero | imm_csr).mux(imm, zero)
        | pc_imm.mux(idis.field("pc"), zero);
    let offers = io.forward.field("csr_offers");
    let matches_csr = |offer: Value<'a>| offer.field("index").eq(idis.field("csr_code"));
    let csr_value = if policy.lsq_depth == 0 {
        let slot = offers.index(0);
        (slot.field("armed") & matches_csr(slot)).mux(slot.field("data"), csr.data)
    } else {
        csr.data
    };
    let b =
        rr.mux(rs2.data, zero) | (ri | pc_imm | rs2_c).mux(imm, zero) | csr_b.mux(csr_value, zero);
    let src_a = rs1.place(rs1_a, a);
    let src_b = rs2.place(rr, b);
    let src_c = rs2.place(rs2_c, rs2_c.mux(rs2.data, zero));
    moved
        .field("csr_type")
        .connect(csr_b.mux(idis.field("csr_code"), c.uint(0, 3)));

    // With a shared CSR sideband even an armed writer of a different CSR interlocks.
    let commit_blocks = csr.commit_hit & !io.forward.field("commit_armed");
    let csr_busy = (0..offer_count).fold(commit_blocks, |busy, i| {
        let offer = offers.index(i);
        let blocks = if policy.lsq_depth == 0 {
            matches_csr(offer) & !offer.field("armed")
        } else if policy.per_entry_csr {
            matches_csr(offer)
        } else {
            c.uint(1, 1)
        };
        busy | (offer.field("valid") & blocks)
    });
    let operands_ready = !(rs1_a & !rs1.ready) & !((rr | rs2_c) & !rs2.ready) & !(csr_b & csr_busy);
    let operands_ready = if rtl_common::stat::active() {
        operands_ready.dont_touch("operandsReady")
    } else {
        operands_ready
    };

    let (permitted, sources) = if let Some(fp_ctx) = csr.fp {
        let fp_inst = FpIssueIo::instance(&c.instance("fp", &fp::define(c, policy.pipelined_fpu)));
        let commit = wb.valid;
        let outstanding = domain.reg_init("fpOutstanding", c.uint(0, 5));
        let zero5 = c.uint(0, 5);
        let one5 = c.uint(1, 5);
        let drained = !outstanding.or_reduce();
        let offer_busy = (0..offer_count).fold(c.uint(0, 1), |busy, i| {
            busy | offers.index(i).field("valid")
        });
        fp_inst.clock.connect(io.clock);
        fp_inst.reset_n.connect(io.reset_n);
        fp_inst.flush.connect(csr.flush_valid);
        fp_inst.valid.connect(valid);
        fp_inst.drained.connect(drained);
        fp_inst.csr_busy.connect(offer_busy);
        fp_inst.commit.connect(commit);
        fp_inst.enabled.connect(csr.fp_enabled.unwrap());
        fp_inst.outstanding.connect(outstanding);
        fp_inst.op.connect(idis.field("fp_op"));
        fp_inst.inst.connect(idis.field("fp_inst"));
        fp_inst.rs1.connect(rs1.data);
        fp_inst.csr_source.connect(src_a);
        fp_inst.wb.connect(wb.bits.field("data"));
        let ready = moved_ready & operands_ready & fp_inst.ready;
        let issued = valid & ready;
        fp_inst.issue.connect(issued);
        c.when(csr.flush_valid, || outstanding.connect(zero5))
            .elsewhen(issued & !commit, || {
                outstanding.connect((outstanding + one5).bits(4, 0))
            })
            .elsewhen(commit & !issued, || {
                outstanding.connect((outstanding - one5).bits(4, 0))
            });
        fp_ctx.dirty.connect(fp_inst.dirty);
        fp_ctx.fault.connect(fp_inst.illegal);
        if let Some(trace) = io.fp_trace {
            trace.field("valid").connect(fp_inst.trace_valid);
            let bits = trace.field("bits");
            bits.field("write").connect(fp_inst.trace_write);
            bits.field("rd").connect(fp_inst.trace_rd);
            bits.field("data").connect(wb.bits.field("data"));
            bits.field("fcsr").connect(fp_inst.trace_csr);
            bits.field("dirty").connect(fp_inst.dirty);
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

    if rtl_common::stat::active() {
        let stats = rtl_common::stat::StatScope::root()
            .child("core")
            .child("middle");
        let region = rtl_common::stat::StatRegion::new("throughput", "Retire throughput");
        let candidate = valid & moved_ready;
        stats
            .stat(
                c,
                io.clock,
                io.reset_n,
                "operand_wait",
                &region,
                "cycles a payload waits for its own operands",
            )
            .inc(candidate & !operands_ready);
        if csr.fp.is_some() {
            stats
                .stat(
                    c,
                    io.clock,
                    io.reset_n,
                    "fp_wait",
                    &region,
                    "cycles the FP issue gate blocks a payload with ready operands",
                )
                .inc(candidate & operands_ready & !permitted);
        }
    }
    let src = moved.field("src");
    src.index(0).connect(sources[0]);
    src.index(1).connect(sources[1]);
    src.index(2).connect(sources[2]);
    permitted
}
