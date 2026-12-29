mod btb;
mod config;
mod fetch;
mod history;
mod jump;
mod predict;
mod ras;
mod tage;

pub use config::{BpuConfig, Direction, TaggedTable, TargetPolicy};
use rtl_common::fabric::{LiteBus, LiteBusShape};

use crate::{CoreConfig, idu::Idu, signals};
use fetch::{Fetch, Fetched};
use nzea::{
    Circuit, Domain, Generator,
    Type::{Bool, Clock},
    Value, interface, when,
};

#[nzea::named]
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
    let _scope = c.name_scope(name);
    let entries = domain.reg(data.ty().vector(depth));
    let zero = c.uint(0, bits);
    let head = domain.reg_init(zero);
    let tail = domain.reg_init(zero);
    for (ptr, step) in [(head, pop), (tail, push)] {
        when! {
            flush => ptr.connect(zero),
            step => ptr.connect((ptr + c.uint(1, 1)).bits(bits - 1, 0)),
        }
    }
    when!(push => entries.at(tail).connect(data));
    entries.at(head)
}

fn reset_pc(c: &Circuit, cfg: CoreConfig) -> Value<'_> {
    let w = cfg.width();
    c.uint(cfg.reset_pc & (u64::MAX >> (64 - w)), w)
}

interface! {
    pub struct FrontIo(cfg: CoreConfig) {
        #[clock]
        clock: Input(Clock),
        #[reset(active_low)]
        reset_n: Input(Bool),
        flush: Input(signals::Flush(cfg.width())),
        ibus: Output(LiteBus(LiteBusShape::ibus(cfg.width()))),
        #[flatten]
        feedback: Input(signals::BranchFeedback(cfg)),
        issued: Input(Bool),
        ras_clear: Input(Bool),
        out: Output(Decoupled(signals::Decoded(cfg))),
    }
}

pub struct Front(pub CoreConfig);

impl Generator for Front {
    const NAME: &'static str = "Front";
    type Io<'a> = FrontIo<'a>;

    fn parameters(&self) -> CoreConfig {
        self.0
    }

    #[nzea::named]
    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let ifu = Fetch(self.0).instantiate(c);
        ifu.redirect.connect(io.flush);
        ifu.feedback.connect(io.feedback);
        ifu.issued.connect(io.issued);
        ifu.ras_clear.connect(io.ras_clear);
        io.ibus.connect(ifu.ibus);

        let input = ifu.out;
        let out = io.out;
        let depth = self.0.policy.ibuf_depth;
        let fetched = if depth == 0 {
            input.ready.connect(out.ready);
            out.valid.connect(input.valid);
            input.bits
        } else {
            assert!(!self.0.has_c && depth.is_power_of_two() && depth >= 2);
            let flush = io.flush.valid;
            let bits = depth.ilog2() + 1;
            let zero = c.uint(0, bits);
            let one = c.uint(1, 1);
            let count = c.reg_init(zero);
            // Unlike the fall-through ready path of fifo(), a full IBuf never accepts a replacement on the pop edge.
            input.ready.connect(!count.bit(bits - 1));
            out.valid.connect(count.or_reduce());
            let push = input.fire();
            let pop = out.fire();
            when! {
                flush => count.connect(zero),
                push & !pop => count.connect((count + one).bits(bits - 1, 0)),
                pop & !push => count.connect((count - one).bits(bits - 1, 0)),
            }
            Fetched::view(ring(
                c.current_domain(),
                "ibuf",
                depth,
                flush,
                input.bits.value(),
                push,
                pop,
            ))
        };
        let idu = Idu(self.0).instantiate(c);
        idu.inst.connect(fetched.inst);

        out.bits.connect(idu.out);
        if let Some(is_rvc) = out.bits.is_rvc {
            is_rvc.connect(fetched.is_rvc);
        }
        out.bits.pc.connect(fetched.pc);
        out.bits.next_pc.connect(fetched.next_pc);
        out.bits.pht_count.connect(fetched.pht_count);
    }
}
