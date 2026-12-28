mod issue;
mod retire;

use crate::{CoreConfig, fp, signals};
use nzea::{
    Circuit, Decoupled, Generator, Instance, Port,
    Type::{Bool, Clock, UInt},
    Value, decoupled, valid,
};

#[derive(Clone, Copy)]
pub struct MiddleIo<'a> {
    pub clock: Value<'a>,
    pub reset_n: Value<'a>,
    pub decoded: Value<'a>,
    pub moved: Value<'a>,
    pub mem_offset: Value<'a>,
    pub retire: Value<'a>,
    pub forward: Value<'a>,
    pub irq: Value<'a>,
    pub commit: Value<'a>,
    pub flush: Value<'a>,
    pub redirect: Value<'a>,
    pub trap_report: Value<'a>,
    pub fp_trace: Option<Value<'a>>,
}

impl<'a> MiddleIo<'a> {
    pub fn ports(cfg: CoreConfig) -> Vec<Port<'static>> {
        let w = cfg.width();
        let mut ports = vec![
            Port::Input("clock", Clock),
            Port::Input("resetN", Bool),
            Port::Input("decoded", decoupled(signals::decoded(cfg))),
            Port::Output("moved", decoupled(signals::moved(cfg))),
            Port::Output("mem_offset", UInt(12)),
            Port::Input("retire", decoupled(signals::retire(w))),
            Port::Input("forward", signals::forward(cfg)),
            Port::Input("irq", UInt(32)),
            Port::Output("commit", valid(signals::commit(w))),
            Port::Output("flush", signals::flush(w)),
            Port::Input("redirect", signals::flush(w)),
            Port::Output("trap_report", valid(signals::trap(w))),
        ];
        fp::ports(&mut ports, cfg);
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
            decoded: c.signal("decoded"),
            moved: c.signal("moved"),
            mem_offset: c.signal("mem_offset"),
            retire: c.signal("retire"),
            forward: c.signal("forward"),
            irq: c.signal("irq"),
            commit: c.signal("commit"),
            flush: c.signal("flush"),
            redirect: c.signal("redirect"),
            trap_report: c.signal("trap_report"),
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
            reset_n: instance.signal("resetN"),
            decoded: instance.signal("decoded"),
            moved: instance.signal("moved"),
            mem_offset: instance.signal("mem_offset"),
            retire: instance.signal("retire"),
            forward: instance.signal("forward"),
            irq: instance.signal("irq"),
            commit: instance.signal("commit"),
            flush: instance.signal("flush"),
            redirect: instance.signal("redirect"),
            trap_report: instance.signal("trap_report"),
            fp_trace,
        }
    }
}

#[derive(Clone, Copy)]
struct Writeback<'a> {
    valid: Value<'a>,
    bits: Value<'a>,
}

#[derive(Clone, Copy)]
struct CsrRead<'a> {
    data: Value<'a>,
    commit_hit: Value<'a>,
    fp_enabled: Option<Value<'a>>,
    flush_valid: Value<'a>,
    fp: Option<FpContext<'a>>,
}

#[derive(Clone, Copy)]
struct FpContext<'a> {
    dirty: Value<'a>,
    fault: Value<'a>,
    fault_epc: Value<'a>,
}

pub struct Middle(pub CoreConfig);

impl Generator for Middle {
    const NAME: &'static str = "Middle";

    fn ports(&self) -> Vec<Port<'static>> {
        MiddleIo::ports(self.0)
    }

    fn architecture(&self, c: &Circuit) {
        let io = MiddleIo::bind(c, self.0);
        let domain = c.domain(io.clock, !io.reset_n);
        let decoded = Decoupled::bind(io.decoded);
        let moved = Decoupled::bind(io.moved);
        let retire = Decoupled::bind(io.retire);
        let redirect = io.redirect.field("valid");
        let advance = c.wire("advance", Bool);
        let idis_valid = domain.reg_init("idisValid", c.uint(0, 1));
        let idis = domain.reg_enable("idis", decoded.bits, advance);
        io.mem_offset.connect(idis.field("imm").bits(11, 0));

        // EX/WB must commit even on the cycle it raises a redirect.
        retire.ready.connect(c.uint(1, 1));
        let wb = Writeback {
            valid: domain.reg_init("exwbValid", c.uint(0, 1)),
            bits: domain.reg_enable("exwb", retire.bits, retire.valid),
        };
        wb.valid.connect(retire.valid);
        let fp_ctx = if self.0.has_f {
            Some(FpContext {
                dirty: c.wire("fpDirty", Bool),
                fault: domain.reg_init("fpFault", c.uint(0, 1)),
                fault_epc: idis.field("pc"),
            })
        } else {
            None
        };
        if self.0.has_c {
            moved.bits.field("is_rvc").connect(idis.field("is_rvc"));
        }
        let csr = retire::writeback(
            domain,
            io,
            retire,
            wb,
            idis.field("csr_code"),
            fp_ctx,
            self.0.has_c,
        );
        let ready = issue::assemble(
            domain,
            io,
            wb,
            idis,
            (idis_valid & !redirect, advance),
            csr,
            self.0.policy,
        );

        // Consume on redirect without putting the redirect path on decode ready.
        advance.connect(!idis_valid | ready);
        decoded.ready.connect(advance);
        idis_valid.connect(!redirect & (decoded.valid | (idis_valid & !ready)));
        moved.valid.connect(idis_valid & !redirect & ready);
        if rtl_common::stat::active() {
            let stats = rtl_common::stat::StatScope::root()
                .child("core")
                .child("middle");
            let region = rtl_common::stat::StatRegion::new("throughput", "Retire throughput");
            for (name, event, doc) in [
                ("cycle", c.uint(1, 1), "core clock cycles"),
                (
                    "inst_commit",
                    io.commit.field("valid"),
                    "retired instructions",
                ),
                (
                    "flush",
                    redirect,
                    "cycles a redirect cancels younger instructions",
                ),
            ] {
                stats
                    .stat(c, io.clock, io.reset_n, name, &region, doc)
                    .inc(event);
            }
            stats.rule(
                "ipc",
                "stat_core_middle_inst_commit / stat_core_middle_cycle",
                &region,
                "",
                4,
                "instructions per cycle",
            );
        }
    }
}
