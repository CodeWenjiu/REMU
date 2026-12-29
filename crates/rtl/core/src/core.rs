use crate::{CoreConfig, back::execute::Back, front::Front, middle::Middle, signals};
use nzea::{
    Circuit, Generator,
    Type::{Bool, Clock, UInt},
    interface, link,
};
use rtl_common::fabric::{AddrRange, Buffer, BufferPolicy::Skid, LiteBus, LiteBusShape};
use rtl_common::stat::{ChannelEvents, channel, stats};

interface! {
    pub struct CoreIo(cfg: CoreConfig) {
        #[clock]
        clock: Input(Clock),
        #[reset(active_low)]
        reset_n: Input(Bool),
        ibus: Output(LiteBus(LiteBusShape::ibus(cfg.width()))),
        dbus: Output(LiteBus(LiteBusShape::dbus(cfg.width()))),
        commit_msg: Output(Valid(signals::Commit(cfg.width()))),
        trap_report: Output(Valid(signals::Trap(cfg.width()))),
        irq: Input(UInt(32)),
        #[when(cfg.has_f)]
        fp_trace: Output(Valid(signals::FpTrace(cfg))),
    }
}

pub struct Core(pub CoreConfig);

impl Generator for Core {
    const NAME: &'static str = "Core";
    type Io<'a> = CoreIo<'a>;

    fn parameters(&self) -> CoreConfig {
        self.0
    }

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        self.build(c, io, &rtl_platform::mmio_ranges(false));
    }
}

impl Core {
    pub fn define_with_mmio<'a>(
        &self,
        c: &'a Circuit,
        ranges: &[AddrRange],
    ) -> nzea::Definition<'a> {
        self.define_with(c, |child, io| self.build(child, io, ranges))
    }

    fn build<'a>(&self, c: &'a Circuit, io: CoreIo<'a>, ranges: &[AddrRange]) {
        let front = Front(self.0).instantiate(c);
        let middle = Middle(self.0).instantiate(c);
        let back = Back(self.0, ranges).instantiate(c);
        let flush = middle.backend.flush;
        let redirect = signals::Flush {
            valid: flush.valid | back.redirect.valid,
            next_pc: flush.valid.mux(flush.next_pc, back.redirect.next_pc),
        };
        for input in [*front.flush, *middle.redirect] {
            input.connect(redirect);
        }
        link! {
            middle.decoded := front.out;
            back.backend := middle.backend;
            front.feedback := back.feedback;
            middle.irq := io.irq;
            front.issued := middle.backend.moved.fire();
            front.ras_clear := flush.valid;

            io.ibus := Buffer::ro(Skid).flush_on(redirect.valid) := front.ibus;
            io.dbus := Buffer::rw(Skid) := back.dbus;
            io.commit_msg := middle.commit;
            io.trap_report := middle.trap_report;
        }
        stats! {
            core.fetch("Instruction fetch") {
                ibus_req("fetch requests accepted") => io.ibus.req.fire(),
                ibus_resp("fetch responses consumed") => channel(io.ibus.resp),
                ibus_stall("cycles a fetch request waits for the bus") => io.ibus.req.stall(),
                ibus_req_idle("cycles without a fetch request") => io.ibus.req.idle(),
                fetch_fire("instructions delivered to the middle") => front.out.fire(),
            }
        }
        match (io.fp_trace, middle.fp_trace) {
            (Some(dst), Some(src)) => dst.connect(src),
            (None, None) => {}
            _ => unreachable!(),
        }
    }
}

interface! {
    pub struct NzeaCoreIo(cfg: CoreConfig) {
        #[clock]
        clock: Input(Clock),
        #[reset(active_high)]
        reset: Input(Bool),
        ibus: Output(LiteBus(LiteBusShape::ibus(cfg.width()))),
        dbus: Output(LiteBus(LiteBusShape::dbus(cfg.width()))),
        commit_msg: Output(Valid(signals::Commit(cfg.width()))),
        irq: Input(UInt(32)),
        #[when(cfg.has_f)]
        fp_trace: Output(Valid(signals::FpTrace(cfg))),
    }
}

pub struct NzeaCore(pub CoreConfig);

impl Generator for NzeaCore {
    const NAME: &'static str = "NzeaCore";
    type Io<'a> = NzeaCoreIo<'a>;

    fn parameters(&self) -> CoreConfig {
        self.0
    }

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let core = Core(self.0).instantiate(c);
        core.irq.connect(io.irq);
        io.ibus.connect(core.ibus);
        io.dbus.connect(core.dbus);
        io.commit_msg.connect(core.commit_msg);
        match (io.fp_trace, core.fp_trace) {
            (Some(dst), Some(src)) => dst.connect(src),
            (None, None) => {}
            _ => unreachable!(),
        }
    }
}
