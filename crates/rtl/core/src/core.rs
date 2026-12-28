use crate::{
    CoreConfig,
    back::execute::{Back, BackIo},
    front::{Front, FrontIo},
    middle::{Middle, MiddleIo},
    signals,
};
use nzea::{
    Circuit, Decoupled, Generator, Instance, Port,
    Type::{Bool, Clock, UInt},
    Value, valid,
};
use rtl_common::fabric::{
    AddrRange, BufferPolicy, buffered_ro, buffered_rw, connect_decoupled, connect_master_to_slave,
};

#[derive(Clone, Copy)]
pub struct CoreIo<'a> {
    pub clock: Value<'a>,
    pub reset_n: Value<'a>,
    pub ibus: Value<'a>,
    pub dbus: Value<'a>,
    pub commit_msg: Value<'a>,
    pub trap_report: Value<'a>,
    pub irq: Value<'a>,
    pub fp_trace: Option<Value<'a>>,
}

impl<'a> CoreIo<'a> {
    pub fn ports(cfg: CoreConfig) -> Vec<Port<'static>> {
        let w = cfg.width();
        let mut ports = vec![
            Port::Input("clock", Clock),
            Port::Input("resetN", Bool),
            Port::Output("ibus", rtl_common::signals::ibus(w)),
            Port::Output("dbus", rtl_common::signals::dbus(w)),
            Port::Output("commit_msg", valid(signals::commit(w))),
            Port::Output("trap_report", valid(signals::trap(w))),
            Port::Input("irq", UInt(32)),
        ];
        crate::fp::ports(&mut ports, cfg);
        ports
    }

    #[track_caller]
    pub fn bind(c: &'a Circuit, cfg: CoreConfig) -> Self {
        let fp_trace = if cfg.has_f {
            Some(c.signal("fp_trace"))
        } else {
            None
        };
        Self {
            clock: c.signal("clock"),
            reset_n: c.signal("resetN"),
            ibus: c.signal("ibus"),
            dbus: c.signal("dbus"),
            commit_msg: c.signal("commit_msg"),
            trap_report: c.signal("trap_report"),
            irq: c.signal("irq"),
            fp_trace,
        }
    }

    #[track_caller]
    pub fn instance(instance: &Instance<'a>) -> Self {
        Self::bind_instance(instance, false)
    }

    #[track_caller]
    pub fn instance_with_config(instance: &Instance<'a>, cfg: CoreConfig) -> Self {
        Self::bind_instance(instance, cfg.has_f)
    }

    #[track_caller]
    fn bind_instance(instance: &Instance<'a>, has_f: bool) -> Self {
        let fp_trace = if has_f {
            Some(instance.signal("fp_trace"))
        } else {
            None
        };
        Self {
            clock: instance.signal("clock"),
            reset_n: instance.signal("resetN"),
            ibus: instance.signal("ibus"),
            dbus: instance.signal("dbus"),
            commit_msg: instance.signal("commit_msg"),
            trap_report: instance.signal("trap_report"),
            irq: instance.signal("irq"),
            fp_trace,
        }
    }
}

pub struct Core(pub CoreConfig);

impl Generator for Core {
    const NAME: &'static str = "Core";
    fn ports(&self) -> Vec<Port<'static>> {
        CoreIo::ports(self.0)
    }
    fn architecture(&self, c: &Circuit) {
        self.build(c, &rtl_platform::mmio_ranges(false));
    }
}

impl Core {
    pub fn define_with_mmio<'a>(
        &self,
        c: &'a Circuit,
        ranges: &[AddrRange],
    ) -> nzea::Definition<'a> {
        c.define(Self::NAME, &self.ports(), |child| self.build(child, ranges))
    }

    fn build(&self, c: &Circuit, ranges: &[AddrRange]) {
        let io = CoreIo::bind(c, self.0);
        let domain = c.domain(io.clock, !io.reset_n);
        let front = FrontIo::instance(&c.instance("front", &Front(self.0).define(c)));
        let middle = MiddleIo::instance(&c.instance("middle", &Middle(self.0).define(c)), self.0);
        let back = BackIo::instance(&c.instance("back", &Back(self.0, ranges).define(c)));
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

#[derive(Clone, Copy)]
pub struct NzeaCoreIo<'a> {
    pub clock: Value<'a>,
    pub reset: Value<'a>,
    pub ibus: Value<'a>,
    pub dbus: Value<'a>,
    pub commit_msg: Value<'a>,
    pub irq: Value<'a>,
    pub fp_trace: Option<Value<'a>>,
}

impl<'a> NzeaCoreIo<'a> {
    pub fn ports(cfg: CoreConfig) -> Vec<Port<'static>> {
        let w = cfg.width();
        let mut ports = vec![
            Port::Input("clock", Clock),
            Port::Input("reset", Bool),
            Port::Output("ibus", rtl_common::signals::ibus(w)),
            Port::Output("dbus", rtl_common::signals::dbus(w)),
            Port::Output("commit_msg", valid(signals::commit(w))),
            Port::Input("irq", UInt(32)),
        ];
        crate::fp::ports(&mut ports, cfg);
        ports
    }

    #[track_caller]
    pub fn bind(c: &'a Circuit, cfg: CoreConfig) -> Self {
        let fp_trace = if cfg.has_f {
            Some(c.signal("fp_trace"))
        } else {
            None
        };
        Self {
            clock: c.signal("clock"),
            reset: c.signal("reset"),
            ibus: c.signal("ibus"),
            dbus: c.signal("dbus"),
            commit_msg: c.signal("commit_msg"),
            irq: c.signal("irq"),
            fp_trace,
        }
    }

    #[track_caller]
    pub fn instance(instance: &Instance<'a>, cfg: CoreConfig) -> Self {
        let fp_trace = if cfg.has_f {
            Some(instance.signal("fp_trace"))
        } else {
            None
        };
        Self {
            clock: instance.signal("clock"),
            reset: instance.signal("reset"),
            ibus: instance.signal("ibus"),
            dbus: instance.signal("dbus"),
            commit_msg: instance.signal("commit_msg"),
            irq: instance.signal("irq"),
            fp_trace,
        }
    }
}

pub struct NzeaCore(pub CoreConfig);

impl Generator for NzeaCore {
    const NAME: &'static str = "NzeaCore";
    fn ports(&self) -> Vec<Port<'static>> {
        NzeaCoreIo::ports(self.0)
    }
    fn architecture(&self, c: &Circuit) {
        let io = NzeaCoreIo::bind(c, self.0);
        let core =
            CoreIo::instance_with_config(&c.instance("core", &Core(self.0).define(c)), self.0);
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
