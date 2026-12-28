use super::{
    predict::{Bpu, BpuIo},
    reset_pc,
};
use crate::{CoreConfig, signals};
use nzea::{
    Circuit, Decoupled, Generator, Port,
    Type::{Bool, Clock, UInt},
    Value, bundle, decoupled, interface,
};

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
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        ibus: Output(rtl_common::signals::ibus(cfg.width())),
        redirect: Input(signals::flush(cfg.width())),
        bp_update: Input(signals::bp_update(cfg)),
        issued: Input(Bool),
        resolution: Input(nzea::valid(Bool)),
        ras_clear: Input(Bool),
        out: Output(decoupled(Fetched::ty(cfg.width()))),
    }
}

pub(super) struct Fetch(pub(super) CoreConfig);

impl Generator for Fetch {
    const NAME: &'static str = "Ifu";

    fn ports(&self) -> Vec<Port<'static>> {
        FetchIo::ports(self.0)
    }

    fn architecture(&self, c: &Circuit) {
        if let Some(geometry) = self.0.policy.bpu {
            geometry.validate();
        }
        let w = self.0.width();
        let io = FetchIo::bind(c);
        let domain = c.domain(io.clock, !io.reset_n);
        let req = Decoupled::bind(io.ibus.field("req"));
        let resp = Decoupled::bind(io.ibus.field("resp"));
        let out = Decoupled::bind(io.out);
        let fetched = Fetched::bind(out.bits);
        let redirect = io.redirect.field("valid");
        let pc = domain.reg_init("pc", reset_pc(c, self.0));
        let epoch = domain.reg_init("epoch", c.uint(0, 4));
        let meta_pc = domain.reg("metaPc", UInt(w).vector(4));

        let head = domain.reg_init("metaHead", c.uint(0, 2));
        let tail = domain.reg_init("metaTail", c.uint(0, 2));
        let full = domain.reg_init("metaFull", c.uint(0, 1));

        let offset_bits = (w / 8).ilog2();
        let addr = pc.bits(w - 1, offset_bits).cat(c.uint(0, offset_bits));
        let config = self.0.policy.bpu.filter(|_| !self.0.has_c);
        let early = config.is_some_and(|b| b.early_restart);
        let correction = config
            .filter(|b| b.staged || b.predecode != crate::Predecode::Off)
            .map(|_| {
                if early {
                    (
                        c.wire("earlyRedirect", Bool),
                        c.wire("earlyTarget", UInt(w)),
                    )
                } else {
                    (
                        domain.reg_init("predecodeRedirect", c.uint(0, 1)),
                        domain.reg("predecodeTarget", UInt(w)),
                    )
                }
            });
        let correcting = correction.map_or(c.uint(0, 1), |(valid, _)| valid);
        let restart = redirect
            | if early {
                correcting & out.ready
            } else {
                correcting
            };
        let space = c.wire("snapshotSpace", Bool);
        if config.is_none() {
            space.connect(c.uint(1, 1));
        }
        req.valid
            .connect(!full & space & if self.0.has_c { !redirect } else { !correcting });
        req.bits.field("addr").connect(addr);
        req.bits.field("user").connect(epoch);
        req.bits.field("id").connect(c.uint(0, 1));
        let advance = req.fire().node("advance");
        let predict_advance = if early {
            !full & space & req.ready
        } else {
            advance
        };

        let current = resp.bits.field("user").eq(epoch);
        let resp_pc = meta_pc.at(head);
        let data = resp.bits.field("data");
        let inst = if w == 64 {
            resp_pc.bit(2).mux(data.bits(63, 32), data.bits(31, 0))
        } else {
            data
        };
        let next_pc = c.wire("fetchNext", UInt(w));
        let available = resp.valid & current & !redirect;
        let pop = resp.fire() & current & !restart;
        let predicted = if self.0.has_c {
            self.halfwords(c, io, resp_pc, inst, pop);
            let aligned = pc.bits(w - 1, 2).cat(c.uint(0, 2));
            (aligned + c.uint(4, w)).bits(w - 1, 0)
        } else {
            resp.ready.connect(out.ready);
            out.valid.connect(if early {
                available
            } else {
                available & !correcting
            });
            fetched.pc.connect(resp_pc);
            fetched.inst.connect(inst);
            fetched.is_rvc.connect(c.uint(0, 1));
            let fall_through = (pc + c.uint(4, w)).bits(w - 1, 0);
            match self.0.policy.bpu {
                Some(geometry) => {
                    let meta_next_pc = domain.reg("metaNextPc", UInt(w).vector(4));
                    let meta_pht = domain.reg("metaPht", UInt(2).vector(4));
                    let saved = meta_next_pc.at(head);
                    fetched.pht_count.connect(meta_pht.at(head));

                    let bpu = BpuIo::instance(&c.instance("bpu", &Bpu(self.0, geometry).define(c)));
                    bpu.clock.connect(io.clock);
                    bpu.reset_n.connect(io.reset_n);
                    bpu.lookup_pc.connect(next_pc);
                    bpu.fall_through.connect(fall_through);
                    bpu.update.connect(io.bp_update);
                    bpu.ras_clear.connect(io.ras_clear);
                    bpu.advance.connect(predict_advance);
                    let response = super::history::track(
                        domain,
                        geometry,
                        self.0.policy.ibuf_depth,
                        io,
                        bpu,
                        restart,
                        saved,
                    );
                    space.connect(response.space);
                    let corrected = if let Some((valid, address)) = correction {
                        let (steer, target) = if geometry.predecode == crate::Predecode::Off {
                            (response.change, response.target)
                        } else {
                            let (jump, dest) = super::jump::predecode(
                                domain,
                                geometry.predecode,
                                inst,
                                resp_pc,
                                response.predicted,
                                out.fire(),
                                redirect,
                            );
                            if geometry.staged {
                                (
                                    jump | response.change,
                                    inst.bits(6, 0)
                                        .eq(c.uint(0x63, 7))
                                        .mux(response.target, dest),
                                )
                            } else {
                                (jump, dest)
                            }
                        };
                        valid.connect(if early {
                            resp.valid & current & steer
                        } else {
                            out.fire() & steer
                        });
                        address.connect(target);
                        steer.mux(target, saved)
                    } else {
                        saved
                    };
                    fetched.next_pc.connect(corrected);
                    c.when(advance, || {
                        meta_next_pc.at(tail).connect(bpu.pred_next_pc);
                        meta_pht.at(tail).connect(bpu.pred_count);
                    });
                    bpu.pred_next_pc
                }
                None => {
                    fetched
                        .next_pc
                        .connect((resp_pc + c.uint(4, w)).bits(w - 1, 0));
                    fetched.pht_count.connect(c.uint(0, 2));
                    fall_through
                }
            }
        };
        let step = predict_advance.mux(predicted, pc);
        let selected = correction.map_or(step, |(valid, target)| valid.mux(target, step));
        next_pc.connect(redirect.mux(io.redirect.field("next_pc"), selected));
        pc.connect(next_pc.dont_touch("nextPc"));

        let one = c.uint(1, 1);
        let next_tail = (tail + one).bits(1, 0);
        c.when(advance, || {
            meta_pc.at(tail).connect(pc);
            tail.connect(next_tail);
        });
        c.when(pop, || head.connect((head + one).bits(1, 0)));
        c.when(restart | pop, || full.connect(c.uint(0, 1)))
            .elsewhen(advance, || full.connect(next_tail.eq(head)));
        c.when(restart, || {
            epoch.connect((epoch + one).bits(3, 0));
            head.connect(c.uint(0, 2));
            tail.connect(c.uint(0, 2));
        });
    }
}

impl Fetch {
    fn halfwords<'a>(
        &self,
        c: &'a Circuit,
        io: FetchIo<'a>,
        resp_pc: Value<'a>,
        word: Value<'a>,
        push: Value<'a>,
    ) {
        let w = self.0.width();
        let domain = c.domain(io.clock, !io.reset_n);
        let out = Decoupled::bind(io.out);
        let fetched = Fetched::bind(out.bits);
        let redirect = io.redirect.field("valid");
        let pc = domain.reg_init("decodePc", reset_pc(c, self.0));
        let data = domain.reg("hwData", UInt(16).vector(8));
        let head = domain.reg_init("hwHead", c.uint(0, 3));
        let tail = domain.reg_init("hwTail", c.uint(0, 3));
        let count = domain.reg_init("hwCount", c.uint(0, 4));
        let low = data.at(head);
        let high = data.at((head + c.uint(1, 1)).bits(2, 0));
        let compressed = low.bits(1, 0).neq(c.uint(3, 2));
        let step = compressed.mux(c.uint(2, w), c.uint(4, w));
        let fall = (pc + step).bits(w - 1, 0);
        let need = compressed.mux(c.uint(1, 4), c.uint(2, 4));
        let available = count.geq(c.uint(2, 4)) | (count.or_reduce() & compressed);
        out.valid.connect(available & !redirect);
        fetched.pc.connect(pc);
        fetched
            .inst
            .connect(compressed.mux(crate::rvc::expand(c, low, self.0), high.cat(low)));
        fetched.is_rvc.connect(compressed);
        fetched.next_pc.connect(fall);
        fetched.pht_count.connect(c.uint(0, 2));

        let skip = resp_pc.bit(1);
        let upper = word.bits(31, 16);
        let added = push.mux(skip.mux(c.uint(1, 4), c.uint(2, 4)), c.uint(0, 4));
        let removed = out.fire().mux(need, c.uint(0, 4));
        Decoupled::bind(io.ibus.field("resp"))
            .ready
            .connect(count.leq(c.uint(6, 4)) | redirect);
        c.when(push, || {
            data.at(tail).connect(skip.mux(upper, word.bits(15, 0)));
            c.when(!skip, || {
                data.at((tail + c.uint(1, 1)).bits(2, 0)).connect(upper)
            });
        });
        pc.connect(redirect.mux(io.redirect.field("next_pc"), out.fire().mux(fall, pc)));
        head.connect(redirect.mux(c.uint(0, 3), (head + removed).bits(2, 0)));
        tail.connect(redirect.mux(c.uint(0, 3), (tail + added).bits(2, 0)));
        count.connect(redirect.mux(c.uint(0, 4), (count + added - removed).bits(3, 0)));
    }
}
