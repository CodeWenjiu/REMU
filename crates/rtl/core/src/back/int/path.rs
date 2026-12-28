use super::{
    Alu, AluStyle, Bru, BruOp, Sysu, SysuOp,
    alu::{AluInput, AluIo},
    bru::{BruInput, BruIo},
    div::{Div, DivInput, DivIo},
    mul::{Mul, MulInput, MulIo},
    sysu::{CSR_WIDTH, SysuInput, SysuIo},
};
use crate::{CoreConfig, CorePolicy, Xlen, signals};
use nzea::{
    Circuit, Field, Generator, Port,
    Type::{self, Bool, Bundle, Clock, UInt},
    Value, interface, sum_matches, valid,
};

const TAG_WIDTH: u32 = 2;
const PHT_WIDTH: u32 = 2;

fn int_face(xlen: Xlen) -> Type {
    let width = xlen.width();
    let slot = Bundle(vec![
        Field::aligned("pc", UInt(width)),
        Field::aligned("next_pc", UInt(width)),
        Field::aligned("pht_count", UInt(PHT_WIDTH)),
        Field::aligned("backend", Bool),
        Field::aligned("op", UInt(Alu(xlen).op_width() + TAG_WIDTH)),
        Field::aligned("rd_index", UInt(5)),
        Field::aligned("jalr_pop", Bool),
        Field::aligned("csr_type", UInt(CSR_WIDTH)),
        Field::aligned("src", UInt(width).vector(3)),
    ]);
    let issue = Bundle(vec![
        Field::aligned("valid", Bool),
        Field::aligned("first", Bool),
        Field::aligned("bits", slot),
    ]);
    let result = Bundle(vec![
        Field::aligned("data", UInt(width)),
        Field::aligned("next_pc", UInt(width)),
        Field::aligned("csr_type", UInt(CSR_WIDTH)),
        Field::aligned("csr_data", UInt(width)),
        Field::aligned("is_mmio", Bool),
        Field::aligned("is_mret", Bool),
    ]);
    let offer = Bundle(vec![
        Field::aligned("csr_type", UInt(CSR_WIDTH)),
        Field::aligned("data", UInt(width)),
    ]);
    Bundle(vec![
        Field::aligned("issue", issue),
        Field::flipped("done", Bool),
        Field::flipped("result", result),
        Field::flipped("csr_offer", valid(offer)),
    ])
}

fn config_face(cfg: CoreConfig, queued: bool) -> Type {
    let width = cfg.width();
    let issue = Bundle(vec![
        Field::aligned("valid", Bool),
        Field::aligned("first", Bool),
        Field::aligned("bits", signals::moved(cfg)),
    ]);
    let offer = Bundle(vec![
        Field::aligned("csr_type", UInt(CSR_WIDTH)),
        Field::aligned("data", UInt(width)),
    ]);
    let mut fields = vec![
        Field::aligned("issue", issue),
        Field::flipped("done", Bool),
        Field::flipped("result", signals::result(width)),
        Field::flipped("csr_offer", valid(offer)),
    ];
    if queued {
        fields.push(super::long::port(width, cfg.policy.lsq_depth));
    }
    Bundle(fields)
}

interface! {
    pub struct IntPathIo(xlen: Xlen) {
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        path: Input(int_face(xlen)),
        mem_drained as "memDrained": Input(Bool),
        redirect: Output(Bundle(vec![
            Field::aligned("valid", Bool),
            Field::aligned("next_pc", UInt(xlen.width())),
        ])),
        bp_update: Output(valid(Bundle(vec![
            Field::aligned("pc", UInt(xlen.width())),
            Field::aligned("taken", Bool),
            Field::aligned("target", UInt(xlen.width())),
            Field::aligned("pht_count", UInt(PHT_WIDTH)),
        ]))),
    }
}

interface! {
    struct IntPathConfigIo(cfg: CoreConfig, queued: bool) {
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        path: Input(config_face(cfg, queued)),
        mem_drained as "memDrained": Input(Bool),
        redirect: Output(signals::flush(cfg.width())),
        bp_update: Output(signals::bp_update(cfg)),
        resolution: Output(valid(Bool)),
    }
}

#[derive(Clone, Copy)]
struct PathIo<'a> {
    clock: Value<'a>,
    reset_n: Value<'a>,
    path: Value<'a>,
    mem_drained: Value<'a>,
    redirect: Value<'a>,
    bp_update: Value<'a>,
    resolution: Option<Value<'a>>,
}

#[derive(Clone, Copy)]
struct PathShape {
    xlen: Xlen,
    policy: CorePolicy,
    payload: u32,
    tag_width: u32,
    has_m: bool,
    queued: bool,
    has_c: bool,
    has_f: bool,
}

fn architecture<'a>(c: &'a Circuit, io: PathIo<'a>, shape: PathShape) {
    let domain = c.domain(io.clock, !io.reset_n);
    let width = shape.xlen.width();
    let payload = shape.payload;
    let tag_width = shape.tag_width;
    let issue = io.path.field("issue");
    let issue_valid = issue.field("valid");
    let issue_first = issue.field("first");
    let slot = issue.field("bits");
    let pc = slot.field("pc");
    let predicted = slot.field("next_pc");
    let csr = slot.field("csr_type");
    let src = slot.field("src");
    let a = src.index(0);
    let b = src.index(1);
    let op = slot.field("op");
    let tag = op.bits(payload + tag_width - 1, payload);
    let is_alu = tag.eq(c.uint(0, tag_width));
    let is_bru = tag.eq(c.uint(1, tag_width));
    let is_mul = if shape.has_m {
        tag.eq(c.uint(2, tag_width))
    } else {
        c.uint(0, 1)
    };
    let is_div = if shape.has_m {
        tag.eq(c.uint(3, tag_width))
    } else {
        c.uint(0, 1)
    };
    let is_sysu = tag.eq(c.uint(if shape.has_m { 4 } else { 2 }, tag_width));
    let resolved = (issue_valid & issue_first & is_bru).node("branchResolved");
    let step = if shape.has_c {
        slot.field("is_rvc").mux(c.uint(2, width), c.uint(4, width))
    } else {
        c.uint(4, width)
    };
    let fall = (pc + step).bits(width - 1, 0);
    let early = shape.xlen == Xlen::Rv32 && shape.policy.alu == AluStyle::Carry;
    let unit = Alu(shape.xlen).with_style(shape.policy.alu);
    let alu = AluIo::instance(&c.instance("alu", &unit.define(c)));
    let alu_in = AluInput::bind(alu.input);
    let alu_op = op.bits(payload - 1, 0);
    // Clearing the RV32 opcode suppresses data without suppressing the JALR adder.
    alu_in.op.connect(if early {
        is_alu.mux(alu_op, c.uint(0, payload))
    } else {
        alu_op
    });
    alu_in.a.connect(a);
    alu_in.b.connect(b);

    let bru = BruIo::instance(&c.instance("bru", &Bru(shape.xlen).define(c)));
    let bru_in = BruInput::bind(bru.input);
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
    io.redirect
        .field("valid")
        .connect(resolved & bru.mispredict);
    io.redirect.field("next_pc").connect(bru.next_pc);
    let jal = BruOp::Jal.is_set(bru_in.op);
    let jalr = BruOp::Jalr.is_set(bru_in.op);
    let rd = slot.field("rd_index");
    let push = (jal | jalr) & (rd.eq(c.uint(1, 5)) | rd.eq(c.uint(5, 5)));
    let pop = jalr & slot.field("jalr_pop");
    if rtl_common::stat::active() {
        let stats = rtl_common::stat::StatScope::root()
            .child("core")
            .child("back")
            .child("int");
        let region = rtl_common::stat::StatRegion::new("bp", "Branch prediction");
        let counter =
            |name: &str, doc: &str| stats.stat(c, io.clock, io.reset_n, name, &region, doc);
        let branch = counter("bp_branch", "resolved branches");
        let taken = counter("bp_taken", "resolved branches that were taken");
        let missed = counter("bp_mispred", "branches whose prediction was wrong");
        let miss = resolved & bru.mispredict;
        branch.inc(resolved);
        taken.inc(resolved & bru.taken);
        missed.inc(miss);
        for (name, matches) in [
            ("conditional", !jal & !jalr),
            ("jal", jal & !push),
            ("jalr", jalr & !push & !pop),
            ("call", push & !pop),
            ("return", pop & !push),
            ("coroutine", pop & push),
        ] {
            counter(&format!("bp_{name}"), &format!("resolved {name} transfers"))
                .inc(resolved & matches);
            counter(
                &format!("bp_{name}_mispred"),
                &format!("mispredicted {name} transfers"),
            )
            .inc(miss & matches);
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
    let sys_in = SysuInput::bind(sysu.input);
    sys_in.op.connect(sys_op);
    sys_in.rs1.connect(a);
    sys_in.old.connect(b);
    sys_in.csr_type.connect(csr);
    let fence = is_sysu & sys_op.eq(c.uint(SysuOp::Fence as u64, SysuOp::WIDTH));

    let zero = c.uint(0, width);
    let zero_bit = c.uint(0, 1);
    let one_bit = c.uint(1, 1);
    let (serial_done, mul_data, div_data) = if shape.has_m {
        let mul_unit = Mul(shape.xlen, shape.policy.mul);
        let mul_op_width = mul_unit.op_width();
        let mul = MulIo::instance(&c.instance("mul", &mul_unit.define(c)));
        mul.clock.connect(io.clock);
        mul.reset_n.connect(io.reset_n);
        let mul_in = MulInput::bind(mul.input);
        mul_in.a.connect(a);
        mul_in.b.connect(b);
        mul_in.op.connect(op.bits(mul_op_width - 1, 0));

        let div_unit = Div(shape.xlen, shape.policy.div);
        let div_op_width = div_unit.op_width();
        let div = DivIo::instance(&c.instance("div", &div_unit.define(c)));
        div.clock.connect(io.clock);
        div.reset_n.connect(io.reset_n);
        let div_in = DivInput::bind(div.input);
        div_in.a.connect(a);
        div_in.b.connect(b);
        div_in.op.connect(op.bits(div_op_width - 1, 0));

        let mul_sel = issue_valid & is_mul;
        let div_sel = issue_valid & is_div;
        if shape.queued {
            super::long::schedule(
                domain,
                io.path.field("long"),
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
        let serial_held = domain.reg_init("serialHeld", zero_bit);
        c.when(issue_first | !issue_valid, || serial_held.connect(zero_bit));
        c.when(serial_done, || serial_held.connect(one_bit));
        issue_valid & (fast_done | serial_done | (serial_held & !issue_first))
    } else {
        issue_valid & fast_done
    };
    io.path.field("done").connect(done);

    let result = io.path.field("result");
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
    result.field("data").connect(data);
    result
        .field("next_pc")
        .connect((is_bru & bru.taken).mux(bru.target, fall));
    let write = is_sysu & sysu.write;
    result
        .field("csr_type")
        .connect(write.mux(csr, c.uint(0, CSR_WIDTH)));
    result.field("csr_data").connect(write.mux(sysu.data, zero));
    result.field("is_mmio").connect(c.uint(0, 1));
    result.field("is_mret").connect(is_sysu & sysu.mret);
    let offer = io.path.field("csr_offer");
    offer.field("valid").connect(is_sysu & sysu.leaves);
    offer.field("bits").field("csr_type").connect(csr);
    offer.field("bits").field("data").connect(sysu.data);

    let update = domain.reg_init("updateValid", c.uint(0, 1));
    update.connect(resolved);
    io.bp_update.field("valid").connect(update);
    let bits = io.bp_update.field("bits");
    let conditional = !(jal | jalr);
    if let Some(direction) = io.resolution {
        direction.field("valid").connect(resolved & conditional);
        direction.field("bits").connect(bru.taken);
    }
    if shape
        .policy
        .bpu
        .is_some_and(|b| b.target_policy != crate::TargetPolicy::Shared)
    {
        bits.field("conditional").connect(domain.reg_enable(
            "updateConditional",
            conditional,
            resolved,
        ));
    }
    if shape.policy.bpu.and_then(|b| b.ras_depth).is_some() {
        bits.field("push")
            .connect(domain.reg_enable("updatePush", push, resolved));
        bits.field("pop")
            .connect(domain.reg_enable("updatePop", pop, resolved));
        bits.field("link")
            .connect(domain.reg_enable("updateLink", fall, resolved & push));
    }
    for (field, name, data) in [
        ("pc", "updatePc", pc),
        ("taken", "updateTaken", bru.taken),
        ("target", "updateTarget", bru.target),
        ("pht_count", "updateCount", slot.field("pht_count")),
    ] {
        bits.field(field)
            .connect(domain.reg_enable(name, data, resolved));
    }
}

pub struct IntPath(pub Xlen);

impl IntPath {
    pub fn for_config(cfg: crate::CoreConfig) -> impl Generator {
        ConfiguredIntPath { cfg, queued: false }
    }

    pub(crate) fn for_backend(cfg: crate::CoreConfig) -> impl Generator {
        ConfiguredIntPath {
            cfg,
            queued: cfg.has_m && cfg.policy.lsq_depth != 0,
        }
    }
}

impl Generator for IntPath {
    const NAME: &'static str = "IntPath";

    fn ports(&self) -> Vec<Port<'static>> {
        IntPathIo::ports(self.0)
    }

    fn architecture(&self, c: &Circuit) {
        let io = IntPathIo::bind(c);
        architecture(
            c,
            PathIo {
                clock: io.clock,
                reset_n: io.reset_n,
                path: io.path,
                mem_drained: io.mem_drained,
                redirect: io.redirect,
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
                has_c: false,
                has_f: false,
            },
        );
    }
}

struct ConfiguredIntPath {
    cfg: CoreConfig,
    queued: bool,
}

impl Generator for ConfiguredIntPath {
    const NAME: &'static str = "IntPath";

    fn ports(&self) -> Vec<Port<'static>> {
        IntPathConfigIo::ports(self.cfg, self.queued)
    }

    fn architecture(&self, c: &Circuit) {
        let io = IntPathConfigIo::bind(c);
        let payload = Alu(self.cfg.xlen).op_width();
        architecture(
            c,
            PathIo {
                clock: io.clock,
                reset_n: io.reset_n,
                path: io.path,
                mem_drained: io.mem_drained,
                redirect: io.redirect,
                bp_update: io.bp_update,
                resolution: Some(io.resolution),
            },
            PathShape {
                xlen: self.cfg.xlen,
                policy: self.cfg.policy,
                payload,
                tag_width: self.cfg.op_width() - payload,
                has_m: self.cfg.has_m,
                queued: self.queued,
                has_c: self.cfg.has_c,
                has_f: self.cfg.has_f,
            },
        );
    }
}
