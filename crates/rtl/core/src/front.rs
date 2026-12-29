mod btb;
mod buffer;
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
use fetch::Fetch;
use nzea::{
    Circuit, Generator,
    Type::{Bool, Clock},
    Value, interface, link,
};

fn reset_pc(c: &Circuit, cfg: CoreConfig) -> Value<'_> {
    rtl_common::arith::const_uint(c, cfg.reset_pc, cfg.width())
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

    fn validate_parameters(&self) {
        let depth = self.0.policy.ibuf_depth;
        assert!(
            depth == 0 || (!self.0.has_c && depth >= 2 && depth.is_power_of_two()),
            "buffered fetch requires a power-of-two depth >= 2 and an ISA without C"
        );
    }

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let ifu = Fetch(self.0).instantiate(c);
        link! {
            ifu.redirect := io.flush;
            ifu.feedback := io.feedback;
            ifu.issued := io.issued;
            ifu.ras_clear := io.ras_clear;
            io.ibus := ifu.ibus;
        }

        let fetched =
            buffer::instructions(self.0.policy.ibuf_depth, io.flush.valid, *ifu.out, *io.out);
        let idu = Idu(self.0).instantiate(c);
        let out = io.out.bits;
        link! {
            idu.inst := fetched.inst;
            out := idu.out;
            out.pc := fetched.pc;
            out.next_pc := fetched.next_pc;
            out.pht_count := fetched.pht_count;
        }
        if let Some(is_rvc) = out.is_rvc {
            is_rvc.connect(fetched.is_rvc);
        }
    }
}
