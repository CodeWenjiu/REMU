use super::{
    Alu, AluStyle, Bru, BruOp, Sysu, SysuOp,
    div::Div,
    mul::Mul,
    sysu::{CSR_WIDTH, SysuIo},
};
use crate::{CoreConfig, CorePolicy, Xlen, signals};
use nzea::{
    Circuit, Generator,
    Type::{Bool, Clock, UInt},
    Value, bundle, interface, sum_matches, when,
};

const TAG_WIDTH: u32 = 2;

bundle! {
    pub struct CsrOffer(width: u32) {
        csr_type: UInt(CSR_WIDTH),
        data: UInt(width),
    }
}

bundle! {
    pub struct IntFace(width: u32, op_width: u32, has_c: bool, depth: u32) {
        issue: signals::Issue(width, op_width, has_c),
        done: Flipped(Bool),
        result: Flipped(signals::ExecResult(width)),
        csr_offer: Flipped(Valid(CsrOffer(width))),
        #[when(depth > 0)]
        long: super::long::LongPort(width, depth),
    }
}

interface! {
    pub struct IntPathIo(xlen: Xlen) {
        #[clock]
        clock: Input(Clock),
        #[reset(active_low)]
        reset_n: Input(Bool),
        path: Input(IntFace(xlen.width(), Alu(xlen).op_width() + TAG_WIDTH, false, 0)),
        mem_drained: Input(Bool),
        redirect: Output(signals::Flush(xlen.width())),
        bp_update: Output(Valid(signals::BpUpdate(xlen.width(), None))),
    }
}

interface! {
    pub(in crate::back) struct IntPathConfigIo(cfg: CoreConfig, queued: bool) {
        #[clock]
        clock: Input(Clock),
        #[reset(active_low)]
        reset_n: Input(Bool),
        path: Input(IntFace(cfg.width(), cfg.op_width(), cfg.has_c, if queued { cfg.policy.lsq_depth } else { 0 })),
        mem_drained: Input(Bool),
        redirect: Output(signals::Flush(cfg.width())),
        #[flatten]
        feedback: Output(signals::BranchFeedback(cfg)),
    }
}

#[derive(Clone, Copy)]
struct PathIo<'a> {
    path: IntFace<'a>,
    mem_drained: Value<'a>,
    redirect: signals::Flush<'a>,
    bp_update: signals::Update<'a>,
    resolution: Option<nzea::Valid<'a>>,
}

#[derive(Clone, Copy)]
struct PathShape {
    xlen: Xlen,
    policy: CorePolicy,
    payload: u32,
    tag_width: u32,
    has_m: bool,
    queued: bool,
    has_f: bool,
}

#[nzea::named]
fn architecture<'a>(c: &'a Circuit, io: PathIo<'a>, shape: PathShape) {
    let domain = c.current_domain();
    let width = shape.xlen.width();
    let payload = shape.payload;
    let tag_width = shape.tag_width;
    let issue = io.path.issue;
    let issue_valid = issue.valid;
    let issue_first = issue.first;
    let slot = issue.bits;
    let pc = slot.pc;
    let predicted = slot.next_pc;
    let csr = slot.csr_type;
    let src = slot.src;
    let a = src.index(0);
    let b = src.index(1);
    let op = slot.op;
    let tag = op.bits(payload + tag_width - 1, payload);
    let is_alu = tag.eq_uint(0);
    let is_bru = tag.eq_uint(1);
    let is_mul = if shape.has_m {
        tag.eq_uint(2)
    } else {
        c.uint(0, 1)
    };
    let is_div = if shape.has_m {
        tag.eq_uint(3)
    } else {
        c.uint(0, 1)
    };
    let is_sysu = tag.eq_uint(if shape.has_m { 4 } else { 2 });
    let resolved = (issue_valid & issue_first & is_bru).node("branchResolved");
    let step = if let Some(is_rvc) = slot.is_rvc {
        is_rvc.mux(c.uint(2, width), c.uint(4, width))
    } else {
        c.uint(4, width)
    };
    let fall = (pc + step).bits(width - 1, 0);
    let early = shape.xlen == Xlen::Rv32 && shape.policy.alu == AluStyle::Carry;
    let unit = Alu(shape.xlen).with_style(shape.policy.alu);
    let alu = unit.instantiate(c);
    let alu_in = alu.input;
    let alu_op = op.bits(payload - 1, 0);
    // Clearing the RV32 opcode suppresses data without suppressing the JALR adder.
    alu_in.op.connect(if early {
        is_alu.mux(alu_op, c.uint(0, payload))
    } else {
        alu_op
    });
    alu_in.a.connect(a);
    alu_in.b.connect(b);

    let bru = Bru(shape.xlen).instantiate(c);
    let bru_in = bru.input;
    bru_in.op.connect(op.bits(BruOp::WIDTH - 1, 0));
    bru_in.base.connect(pc);
    bru_in.offset.connect(b);
    bru_in.rs1.connect(a);
    bru_in.rs2.connect(src.index(2));
    bru_in.predicted.connect(predicted);
    bru_in.fall_through.connect(fall);
    bru_in
        .fall_mismatch
        .connect(!sum_matches("fallMatch", pc, step, predicted, 0));
    bru_in.jalr_sum.connect(alu.sum);
    io.redirect.valid.connect(resolved & bru.mispredict);
    io.redirect.next_pc.connect(bru.next_pc);
    let jal = BruOp::Jal.is_set(bru_in.op);
    let jalr = BruOp::Jalr.is_set(bru_in.op);
    let rd = slot.rd_index;
    let push = (jal | jalr) & (rd.eq_uint(1) | rd.eq_uint(5));
    let pop = jalr & slot.jalr_pop;
    if rtl_common::stat::active() {
        let stats = rtl_common::stat::StatScope::root()
            .child("core")
            .child("back")
            .child("int");
        let region = rtl_common::stat::StatRegion::new("bp", "Branch prediction");
        let count = |name: &str, event, doc: &str| stats.count(name, event, &region, doc);
        let miss = resolved & bru.mispredict;
        let branch = count("bp_branch", resolved, "resolved branches");
        let taken = count(
            "bp_taken",
            resolved & bru.taken,
            "resolved branches that were taken",
        );
        let missed = count("bp_mispred", miss, "branches whose prediction was wrong");
        for (name, matches) in [
            ("conditional", !jal & !jalr),
            ("jal", jal & !push),
            ("jalr", jalr & !push & !pop),
            ("call", push & !pop),
            ("return", pop & !push),
            ("coroutine", pop & push),
        ] {
            count(
                &format!("bp_{name}"),
                resolved & matches,
                &format!("resolved {name} transfers"),
            );
            count(
                &format!("bp_{name}_mispred"),
                miss & matches,
                &format!("mispredicted {name} transfers"),
            );
        }
        let total = branch.name();
        stats.rule(
            "taken_rate",
            &format!("{} / {total} * 100", taken.name()),
            &region,
            "%",
            2,
            "share of resolved branches that were taken, the bias a predictor exploits",
        );
        stats.rule(
            "accuracy",
            &format!("({total} - {}) / {total} * 100", missed.name()),
            &region,
            "%",
            2,
            "share of resolved branches predicted correctly",
        );
    }

    let sysu = SysuIo::instance(&c.instance("sysu", &Sysu(shape.xlen).define_for(c, shape.has_f)));
    let sys_op = op.bits(SysuOp::WIDTH - 1, 0);
    let sys_in = sysu.input;
    sys_in.op.connect(sys_op);
    sys_in.rs1.connect(a);
    sys_in.old.connect(b);
    sys_in.csr_type.connect(csr);
    let fence = is_sysu & sys_op.eq_uint(SysuOp::Fence as u64);

    let zero = c.uint(0, width);
    let zero_bit = c.uint(0, 1);
    let one_bit = c.uint(1, 1);
    let (serial_done, mul_data, div_data) = if shape.has_m {
        let mul_unit = Mul(shape.xlen, shape.policy.mul);
        let mul_op_width = mul_unit.op_width();
        let mul = mul_unit.instantiate(c);
        let mul_in = mul.input;
        mul_in.a.connect(a);
        mul_in.b.connect(b);
        mul_in.op.connect(op.bits(mul_op_width - 1, 0));

        let div_unit = Div(shape.xlen, shape.policy.div);
        let div_op_width = div_unit.op_width();
        let div = div_unit.instantiate(c);
        let div_in = div.input;
        div_in.a.connect(a);
        div_in.b.connect(b);
        div_in.op.connect(op.bits(div_op_width - 1, 0));

        let mul_sel = issue_valid & is_mul;
        let div_sel = issue_valid & is_div;
        if shape.queued {
            super::long::schedule(
                domain,
                *io.path.long.expect("queued integer path"),
                shape.policy.mul,
                mul,
                div,
                mul_sel,
                div_sel,
            );
            (zero_bit, zero, zero)
        } else {
            mul.start.connect(mul_sel & issue_first);
            div.start.connect(div_sel & issue_first);
            mul.kill.connect(!mul_sel);
            div.kill.connect(!div_sel);
            (mul.done | div.done, mul.data, div.data)
        }
    } else {
        (zero_bit, zero, zero)
    };

    let single_cycle = is_alu | is_bru | is_sysu;
    let fast_done = single_cycle & (!fence | io.mem_drained);
    let done = if shape.has_m && !shape.queued {
        let serial_held = domain.reg_init(zero_bit);
        when!(issue_first | !issue_valid => serial_held.connect(zero_bit));
        when!(serial_done => serial_held.connect(one_bit));
        issue_valid & (fast_done | serial_done | (serial_held & !issue_first))
    } else {
        issue_valid & fast_done
    };
    io.path.done.connect(done);

    let result = io.path.result;
    let other = if shape.has_m && !shape.queued {
        is_mul.mux(mul_data, is_div.mux(div_data, is_sysu.mux(b, fall)))
    } else {
        is_sysu.mux(b, fall)
    };
    let data = if early {
        alu.data | is_alu.mux(zero, other).dont_touch("nonAluData")
    } else {
        is_alu.mux(alu.data, other)
    };
    result.data.connect(data);
    result
        .next_pc
        .connect((is_bru & bru.taken).mux(bru.target, fall));
    let write = is_sysu & sysu.write;
    result
        .csr_type
        .connect(write.mux(csr, c.uint(0, CSR_WIDTH)));
    result.csr_data.connect(write.mux(sysu.data, zero));
    result.is_mmio.connect(c.uint(0, 1));
    result.is_mret.connect(is_sysu & sysu.mret);
    let offer = io.path.csr_offer;
    offer.valid.connect(is_sysu & sysu.leaves);
    offer.bits.csr_type.connect(csr);
    offer.bits.data.connect(sysu.data);

    let update = domain.reg_init(c.uint(0, 1));
    update.connect(resolved);
    io.bp_update.valid.connect(update);
    let bits = io.bp_update.bits;
    let conditional = !(jal | jalr);
    if let Some(direction) = io.resolution {
        direction.valid.connect(resolved & conditional);
        direction.bits.connect(bru.taken);
    }
    if let Some(port) = bits.conditional {
        port.connect(domain.reg_enable(conditional, resolved));
    }
    if let (Some(push_out), Some(pop_out), Some(link)) = (bits.push, bits.pop, bits.link) {
        push_out.connect(domain.reg_enable(push, resolved));
        pop_out.connect(domain.reg_enable(pop, resolved));
        link.connect(domain.reg_enable(fall, resolved & push));
    }
    for (field, data) in [
        (bits.pc, pc),
        (bits.taken, bru.taken),
        (bits.target, bru.target),
        (bits.pht_count, slot.pht_count),
    ] {
        field.connect(domain.reg_enable(data, resolved));
    }
}

pub struct IntPath(pub Xlen);

impl IntPath {
    pub fn for_config(cfg: crate::CoreConfig) -> impl Generator {
        ConfiguredIntPath { cfg, queued: false }
    }

    pub(in crate::back) fn for_backend(cfg: crate::CoreConfig) -> ConfiguredIntPath {
        ConfiguredIntPath {
            cfg,
            queued: cfg.has_m && cfg.policy.lsq_depth != 0,
        }
    }
}

impl Generator for IntPath {
    const NAME: &'static str = "IntPath";
    type Io<'a> = IntPathIo<'a>;

    fn parameters(&self) -> Xlen {
        self.0
    }

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        architecture(
            c,
            PathIo {
                path: *io.path,
                mem_drained: io.mem_drained,
                redirect: *io.redirect,
                bp_update: io.bp_update,
                resolution: None,
            },
            PathShape {
                xlen: self.0,
                policy: CorePolicy::FPGA,
                payload: Alu(self.0).op_width(),
                tag_width: TAG_WIDTH,
                has_m: false,
                queued: false,
                has_f: false,
            },
        );
    }
}

pub(in crate::back) struct ConfiguredIntPath {
    cfg: CoreConfig,
    queued: bool,
}

impl Generator for ConfiguredIntPath {
    const NAME: &'static str = "IntPath";
    type Io<'a> = IntPathConfigIo<'a>;

    fn parameters(&self) -> (CoreConfig, bool) {
        (self.cfg, self.queued)
    }

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let payload = Alu(self.cfg.xlen).op_width();
        architecture(
            c,
            PathIo {
                path: *io.path,
                mem_drained: io.mem_drained,
                redirect: *io.redirect,
                bp_update: io.feedback.bp_update,
                resolution: Some(*io.feedback.resolution),
            },
            PathShape {
                xlen: self.cfg.xlen,
                policy: self.cfg.policy,
                payload,
                tag_width: self.cfg.op_width() - payload,
                has_m: self.cfg.has_m,
                queued: self.queued,
                has_f: self.cfg.has_f,
            },
        );
    }
}
