mod issue;
mod retire;

use crate::{CoreConfig, signals};
use nzea::{
    Circuit, Decoupled, Generator,
    Type::{Bool, Clock, UInt},
    Value, decoupled, interface, valid,
};

interface! {
    pub struct MiddleIo(cfg: CoreConfig) {
        clock: Input(Clock),
        reset_n: Input(Bool),
        decoded: Input(decoupled(signals::decoded(cfg))),
        moved: Output(decoupled(signals::moved(cfg))),
        mem_offset: Output(UInt(12)),
        retire: Input(decoupled(signals::retire(cfg.width()))),
        forward: Input(signals::forward(cfg)),
        irq: Input(UInt(32)),
        commit: Output(valid(signals::commit(cfg.width()))),
        flush: Output(signals::flush(cfg.width())),
        redirect: Input(signals::flush(cfg.width())),
        trap_report: Output(valid(signals::trap(cfg.width()))),
        #[when(cfg.has_f)]
        fp_trace: Output(valid(signals::fp_trace(cfg))),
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
    type Io<'a> = MiddleIo<'a>;

    fn parameters(&self) -> CoreConfig {
        self.0
    }

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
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
