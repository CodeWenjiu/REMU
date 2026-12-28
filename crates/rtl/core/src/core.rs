use crate::{CoreConfig, back::execute::Back, front::Front, middle::Middle, signals};
use nzea::{
    Circuit, Decoupled, Generator,
    Type::{Bool, Clock, UInt},
    interface, valid,
};
use rtl_common::fabric::{
    AddrRange, BufferPolicy, buffered_ro, buffered_rw, connect_decoupled, connect_master_to_slave,
};

interface! {
    pub struct CoreIo(cfg: CoreConfig) {
        clock: Input(Clock),
        reset_n: Input(Bool),
        ibus: Output(rtl_common::signals::ibus(cfg.width())),
        dbus: Output(rtl_common::signals::dbus(cfg.width())),
        commit_msg: Output(valid(signals::commit(cfg.width()))),
        trap_report: Output(valid(signals::trap(cfg.width()))),
        irq: Input(UInt(32)),
        #[when(cfg.has_f)]
        fp_trace: Output(valid(signals::fp_trace(cfg))),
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
        let domain = c.domain(io.clock, !io.reset_n);
        let front = Front(self.0).instantiate(c, "front");
        let middle = Middle(self.0).instantiate(c, "middle");
        let back = Back(self.0, ranges).instantiate(c, "back");
        for (clock, reset_n) in [
            (front.clock, front.reset_n),
            (middle.clock, middle.reset_n),
            (back.clock, back.reset_n),
        ] {
            clock.connect(io.clock);
            reset_n.connect(io.reset_n);
        }
        let retiring = middle.flush.field("valid");
        let redirect = retiring | back.redirect.field("valid");
        let target = retiring.mux(
            middle.flush.field("next_pc"),
            back.redirect.field("next_pc"),
        );
        for input in [front.flush, middle.redirect] {
            input.field("valid").connect(redirect);
            input.field("next_pc").connect(target);
        }
        back.flush.connect(middle.flush);
        for (dst, src) in [
            (middle.decoded, front.out),
            (back.moved, middle.moved),
            (middle.retire, back.retire),
        ] {
            connect_decoupled(Decoupled::bind(dst), Decoupled::bind(src));
        }
        middle.irq.connect(io.irq);
        back.mem_offset.connect(middle.mem_offset);
        middle.forward.connect(back.forward);
        front.bp_update.connect(back.bp_update);
        front.issued.connect(Decoupled::bind(middle.moved).fire());
        front.resolution.connect(back.resolution);
        front.ras_clear.connect(retiring);
        buffered_ro(
            domain,
            "ibusBuffer",
            BufferPolicy::Skid,
            Some(redirect),
            front.ibus,
            io.ibus,
        );
        buffered_rw(domain, "dbusBuffer", BufferPolicy::Skid, back.dbus, io.dbus);
        io.commit_msg.connect(middle.commit);
        io.trap_report.connect(middle.trap_report);
        if rtl_common::stat::active() {
            let stats = rtl_common::stat::StatScope::root().child("core");
            let fetch = rtl_common::stat::StatRegion::new("fetch", "Instruction fetch");
            let req = Decoupled::bind(io.ibus.field("req"));
            let resp = Decoupled::bind(io.ibus.field("resp"));
            let out = Decoupled::bind(front.out);
            for (name, event, doc) in [
                ("ibus_req", req.valid & req.ready, "fetch requests accepted"),
                (
                    "ibus_resp",
                    resp.valid & resp.ready,
                    "fetch responses consumed",
                ),
                (
                    "ibus_stall",
                    req.valid & !req.ready,
                    "cycles a fetch request waits for the bus",
                ),
                (
                    "fetch_fire",
                    out.valid & out.ready,
                    "instructions delivered to the middle",
                ),
            ] {
                stats
                    .stat(c, io.clock, io.reset_n, name, &fetch, doc)
                    .inc(event);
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
        clock: Input(Clock),
        reset: Input(Bool),
        ibus: Output(rtl_common::signals::ibus(cfg.width())),
        dbus: Output(rtl_common::signals::dbus(cfg.width())),
        commit_msg: Output(valid(signals::commit(cfg.width()))),
        irq: Input(UInt(32)),
        #[when(cfg.has_f)]
        fp_trace: Output(valid(signals::fp_trace(cfg))),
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
        let core = Core(self.0).instantiate(c, "core");
        core.clock.connect(io.clock);
        core.reset_n.connect(!io.reset);
        core.irq.connect(io.irq);
        connect_master_to_slave(core.ibus, io.ibus, false);
        connect_master_to_slave(core.dbus, io.dbus, true);
        io.commit_msg.connect(core.commit_msg);
        match (io.fp_trace, core.fp_trace) {
            (Some(dst), Some(src)) => dst.connect(src),
            (None, None) => {}
            _ => unreachable!(),
        }
    }
}
