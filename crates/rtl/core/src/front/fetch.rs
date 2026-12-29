remu_macro::mod_prv!(correction, mixed, requests);

use super::{history, predict::Bpu, reset_pc};
use crate::{CoreConfig, signals};
use correction::Correction;
use nzea::{
    Circuit, Generator,
    Type::{Bool, Clock, UInt},
    Value, bundle, interface, link,
};
use requests::{DEPTH, Requests};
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

    #[nzea::named]
    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let pc = c.reg_init(reset_pc(c, self.0));
        let next_pc = c.wire(pc.ty());
        let restart = c.wire(Bool);
        let requests = requests::fetch(io.ibus, pc, restart);

        let step = if self.0.isa.has_c {
            let steer = mixed::align(self.0, io, requests.word);
            link! {
                io.ibus.req.valid := requests.space & !restart & !steer.block;
                restart := io.redirect.valid | steer.redirect.valid;
            }
            let aligned = pc.bits(pc.width() - 1, 2).cat(c.uint(0, 2));
            let next_word = crate::pc::advance(
                self.0.policy.implementation.pc_step,
                "nextWord",
                aligned,
                None,
            );
            steer
                .redirect
                .valid
                .mux(steer.redirect.next_pc, requests.advance.mux(next_word, pc))
        } else {
            self.words(io, requests, pc, next_pc, restart)
        };

        next_pc.connect(io.redirect.valid.mux(io.redirect.next_pc, step));
        pc.connect(next_pc.dont_touch("nextPc"));
    }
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
        let step = self.0.policy.implementation.pc_step;
        let fall_through = crate::pc::advance(step, "nextWord", pc, None);
        link! {
            io.ibus.resp.ready := io.out.ready;
            io.out.bits.pc := word.pc;
            io.out.bits.inst := word.inst;
            io.out.bits.is_rvc := c.uint(0, 1);
        }

        let Some(cfg) = self.0.policy.frontend.bpu else {
            link! {
                io.ibus.req.valid := requests.space;
                restart := io.redirect.valid;
                io.out.valid := available;
                io.out.bits.next_pc := crate::pc::advance(step, "sequential", word.pc, None);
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
            self.0.policy.frontend.buffer.depth(),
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
}
