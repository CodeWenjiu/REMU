mod btb;
mod config;
mod fetch;
mod history;
mod jump;
mod predict;
mod ras;
mod tage;

pub use config::{BpuConfig, Direction, TaggedTable, TargetPolicy};

use crate::{CoreConfig, idu::Idu, signals};
use fetch::{Fetch, Fetched};
use nzea::{
    Circuit, Decoupled, Domain, Generator,
    Type::{Bool, Clock},
    Value, decoupled, interface, when,
};

fn reg_next<'a>(domain: Domain<'a>, name: &str, value: Value<'a>) -> Value<'a> {
    let reg = domain.reg(name, value.ty());
    reg.connect(value);
    reg
}

fn reg_next_init<'a>(
    domain: Domain<'a>,
    name: &str,
    init: Value<'a>,
    value: Value<'a>,
) -> Value<'a> {
    let reg = domain.reg_init(name, init);
    reg.connect(value);
    reg
}

fn ring<'a>(
    domain: Domain<'a>,
    name: &str,
    depth: u32,
    flush: Value<'a>,
    data: Value<'a>,
    push: Value<'a>,
    pop: Value<'a>,
) -> Value<'a> {
    assert!(depth >= 2 && depth.is_power_of_two());
    let c = domain.circuit();
    let bits = depth.ilog2();
    let entries = domain.reg(name, data.ty().vector(depth));
    let pointer = |suffix: &str, step| {
        let zero = c.uint(0, bits);
        let ptr = domain.reg_init(&format!("{name}{suffix}"), zero);
        when(flush, || ptr.connect(zero))
            .elsewhen(step, || ptr.connect((ptr + c.uint(1, 1)).bits(bits - 1, 0)));
        ptr
    };
    let head = pointer("Head", pop);
    let tail = pointer("Tail", push);
    when(push, || entries.at(tail).connect(data));
    entries.at(head)
}

fn reset_pc(c: &Circuit, cfg: CoreConfig) -> Value<'_> {
    let w = cfg.width();
    c.uint(cfg.reset_pc & (u64::MAX >> (64 - w)), w)
}

interface! {
    pub struct FrontIo(cfg: CoreConfig) {
        clock: Input(Clock),
        reset_n: Input(Bool),
        flush: Input(signals::flush(cfg.width())),
        ibus: Output(rtl_common::signals::ibus(cfg.width())),
        bp_update: Input(signals::bp_update(cfg)),
        issued: Input(Bool),
        resolution: Input(nzea::valid(Bool)),
        ras_clear: Input(Bool),
        out: Output(decoupled(signals::decoded(cfg))),
    }
}

pub struct Front(pub CoreConfig);

impl Generator for Front {
    const NAME: &'static str = "Front";
    type Io<'a> = FrontIo<'a>;

    fn parameters(&self) -> CoreConfig {
        self.0
    }

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let ifu = Fetch(self.0).instantiate(c, "ifu");
        ifu.clock.connect(io.clock);
        ifu.reset_n.connect(io.reset_n);
        ifu.redirect.connect(io.flush);
        ifu.bp_update.connect(io.bp_update);
        ifu.issued.connect(io.issued);
        ifu.resolution.value().connect(io.resolution);
        ifu.ras_clear.connect(io.ras_clear);
        rtl_common::fabric::connect_master_to_slave(ifu.ibus, io.ibus, false);

        let input = ifu.out;
        let out = Decoupled::bind(io.out);
        let depth = self.0.policy.ibuf_depth;
        let fetched = if depth == 0 {
            input.ready.connect(out.ready);
            out.valid.connect(input.valid);
            input.bits
        } else {
            assert!(!self.0.has_c && depth.is_power_of_two() && depth >= 2);
            let domain = c.domain(io.clock, !io.reset_n);
            let flush = io.flush.field("valid");
            let bits = depth.ilog2() + 1;
            let zero = c.uint(0, bits);
            let one = c.uint(1, 1);
            let count = domain.reg_init("ibufCount", zero);
            // Unlike the fall-through ready path of fifo(), a full IBuf never accepts a replacement on the pop edge.
            input.ready.connect(!count.bit(bits - 1));
            out.valid.connect(count.or_reduce());
            let push = input.fire();
            let pop = out.fire();
            when(flush, || count.connect(zero))
                .elsewhen(push & !pop, || {
                    count.connect((count + one).bits(bits - 1, 0))
                })
                .elsewhen(pop & !push, || {
                    count.connect((count - one).bits(bits - 1, 0))
                });
            Fetched::view(ring(
                domain,
                "ibuf",
                depth,
                flush,
                input.bits.value(),
                push,
                pop,
            ))
        };
        let idu = Idu(self.0).instantiate(c, "idu");
        idu.inst.connect(fetched.inst);

        out.bits.connect(idu.out);
        if self.0.has_c {
            out.bits.field("is_rvc").connect(fetched.is_rvc);
        }
        out.bits.field("pc").connect(fetched.pc);
        out.bits.field("next_pc").connect(fetched.next_pc);
        out.bits.field("pht_count").connect(fetched.pht_count);
    }
}
