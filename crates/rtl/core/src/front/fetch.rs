mod correction;
mod requests;

use super::{history, predict::Bpu, reset_pc};
use crate::{CoreConfig, signals};
use correction::Correction;
use nzea::{
    Circuit, Generator,
    Type::{Bool, Clock, UInt},
    Value, bundle, interface, link, when,
};
use requests::{DEPTH, Requests, Word};
use rtl_common::arith::add_wrap;
use rtl_common::fabric::{LiteBus, LiteBusShape};

bundle! {
    pub(super) struct Fetched(w: u32) {
        pc: UInt(w),
        inst: UInt(32),
        is_rvc: Bool,
        next_pc: UInt(w),
        pht_count: UInt(2),
    }
}

interface! {
    pub(super) struct FetchIo(cfg: CoreConfig) {
        #[clock]
        clock: Input(Clock),
        #[reset(active_low)]
        reset_n: Input(Bool),
        ibus: Output(LiteBus(LiteBusShape::ibus(cfg.width()))),
        redirect: Input(signals::Flush(cfg.width())),
        #[flatten]
        feedback: Input(signals::BranchFeedback(cfg)),
        issued: Input(Bool),
        ras_clear: Input(Bool),
        out: Output(Decoupled(Fetched(cfg.width()))),
    }
}

pub(super) struct Fetch(pub(super) CoreConfig);

impl Generator for Fetch {
    const NAME: &'static str = "Ifu";
    type Io<'a> = FetchIo<'a>;

    fn parameters(&self) -> CoreConfig {
        self.0
    }

    fn validate_parameters(&self) {
        if let Some(geometry) = self.0.policy.bpu {
            geometry.validate();
        }
    }

    #[nzea::named]
    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let pc = c.reg_init(reset_pc(c, self.0));
        let next_pc = c.wire(pc.ty());
        let restart = c.wire(Bool);
        let requests = requests::fetch(io.ibus, pc, restart);

        let step = if self.0.has_c {
            self.halfwords(io, requests.word);
            link! {
                io.ibus.req.valid := requests.space & !io.redirect.valid;
                restart := io.redirect.valid;
            }
            let aligned = pc.bits(pc.width() - 1, 2).cat(c.uint(0, 2));
            requests.advance.mux(plus_four(aligned), pc)
        } else {
            self.words(io, requests, pc, next_pc, restart)
        };

        next_pc.connect(io.redirect.valid.mux(io.redirect.next_pc, step));
        pc.connect(next_pc.dont_touch("nextPc"));
    }
}

fn plus_four(pc: Value<'_>) -> Value<'_> {
    add_wrap(pc, pc.uint_like(4), pc.width())
}

impl Fetch {
    #[nzea::named]
    fn words<'a>(
        &self,
        io: FetchIo<'a>,
        requests: Requests<'a>,
        pc: Value<'a>,
        next_pc: Value<'a>,
        restart: Value<'a>,
    ) -> Value<'a> {
        let c = pc.circuit();
        let word = requests.word;
        let available = word.valid & !io.redirect.valid;
        let fall_through = plus_four(pc);
        link! {
            io.ibus.resp.ready := io.out.ready;
            io.out.bits.pc := word.pc;
            io.out.bits.inst := word.inst;
            io.out.bits.is_rvc := c.uint(0, 1);
        }

        let Some(cfg) = self.0.policy.bpu else {
            link! {
                io.ibus.req.valid := requests.space;
                restart := io.redirect.valid;
                io.out.valid := available;
                io.out.bits.next_pc := plus_four(word.pc);
                io.out.bits.pht_count := c.uint(0, 2);
            }
            return requests.advance.mux(fall_through, pc);
        };

        let correction = Correction::new(cfg, io, word.valid);
        let bpu = Bpu(self.0, cfg).instantiate(c);
        link! {
            bpu.lookup_pc := next_pc;
            bpu.fall_through := fall_through;
            bpu.update := io.feedback.bp_update;
            bpu.ras_clear := io.ras_clear;
        }
        let meta_next_pc = c.reg(pc.ty().vector(DEPTH));
        let meta_pht = c.reg(UInt(2).vector(DEPTH));
        let saved = requests.track(meta_next_pc, bpu.pred_next_pc);
        let response = history::track(
            c.current_domain(),
            cfg,
            self.0.policy.ibuf_depth,
            io,
            bpu,
            restart,
            saved,
        );

        let space = requests.space & response.space;
        let predict = if cfg.early_restart {
            space & io.ibus.req.ready
        } else {
            requests.advance
        };
        let fix = correction::choose(cfg, io, response);
        link! {
            io.ibus.req.valid := space & !correction.block;
            restart := io.redirect.valid | correction.restart;
            io.out.valid := available & !correction.squash;
            io.out.bits.next_pc := correction.resolve(fix, saved);
            io.out.bits.pht_count := requests.track(meta_pht, bpu.pred_count);
            bpu.advance := predict;
        }
        correction.select(predict.mux(bpu.pred_next_pc, pc))
    }

    #[nzea::named]
    fn halfwords<'a>(&self, io: FetchIo<'a>, word: Word<'a>) {
        let w = self.0.width();
        let c = word.pc.circuit();
        let push = word.accepted;
        let out = io.out;
        let redirect = io.redirect.valid;
        let pc = c.reg_init(reset_pc(c, self.0));
        let data = c.reg(UInt(16).vector(8));
        let head = c.reg_init(c.uint(0, 3));
        let tail = c.reg_init(c.uint(0, 3));
        let count = c.reg_init(c.uint(0, 4));
        let low = data.at(head);
        let high = data.at((head + c.uint(1, 1)).bits(2, 0));
        let compressed = low.bits(1, 0).neq_uint(3);
        let step = compressed.mux(c.uint(2, w), c.uint(4, w));
        let fall = (pc + step).bits(w - 1, 0);
        let need = compressed.mux(c.uint(1, 4), c.uint(2, 4));
        let available = count.geq_uint(2) | (count.or_reduce() & compressed);
        out.valid.connect(available & !redirect);
        (*out.bits).connect(Fetched {
            pc,
            inst: compressed.mux(crate::rvc::expand(low, self.0), high.cat(low)),
            is_rvc: compressed,
            next_pc: fall,
            pht_count: c.uint(0, 2),
        });

        let skip = word.pc.bit(1);
        let upper = word.inst.bits(31, 16);
        let added = push.mux(skip.mux(c.uint(1, 4), c.uint(2, 4)), c.uint(0, 4));
        let removed = out.fire().mux(need, c.uint(0, 4));
        io.ibus.resp.ready.connect(count.leq_uint(6) | redirect);
        when!(push => {
            data.at(tail).connect(skip.mux(upper, word.inst.bits(15, 0)));
            when!(!skip => data.at((tail + c.uint(1, 1)).bits(2, 0)).connect(upper));
        });
        pc.connect(redirect.mux(io.redirect.next_pc, out.fire().mux(fall, pc)));
        head.connect(redirect.mux(c.uint(0, 3), (head + removed).bits(2, 0)));
        tail.connect(redirect.mux(c.uint(0, 3), (tail + added).bits(2, 0)));
        count.connect(redirect.mux(c.uint(0, 4), (count + added - removed).bits(3, 0)));
    }
}
