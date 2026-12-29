remu_macro::mod_prv!(issue, retire);

use crate::{CoreConfig, signals};
use nzea::{
    Circuit, Generator,
    Type::{Bool, Clock, UInt},
    Value, interface,
};
use rtl_common::stat::{rule, stats};

interface! {
    pub struct MiddleIo(cfg: CoreConfig) {
        #[clock]
        clock: Input(Clock),
        #[reset(active_low)]
        reset_n: Input(Bool),
        decoded: Input(Decoupled(signals::Decoded(cfg))),
        #[flatten]
        backend: Output(signals::BackendLink(cfg)),
        irq: Input(UInt(32)),
        commit: Output(Valid(signals::Commit(cfg.width()))),
        redirect: Input(signals::Flush(cfg.width())),
        trap_report: Output(Valid(signals::Trap(cfg.width()))),
        #[when(cfg.isa.has_f)]
        fp_trace: Output(Valid(signals::FpTrace(cfg))),
    }
}

#[derive(Clone, Copy)]
struct Writeback<'a> {
    valid: Value<'a>,
    bits: signals::Retire<'a>,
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

    fn validate_parameters(&self) {
        self.0.validate().expect("invalid core configuration");
    }

    #[nzea::named]
    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let domain = c.current_domain();
        let decoded = io.decoded;
        let moved = io.backend.moved;
        let retire = io.backend.retire;
        let redirect = io.redirect.valid;
        let advance = c.wire(Bool);
        let idis_valid = domain.reg_init_named("idisValid", c.uint(0, 1));
        let idis = signals::Decoded::bind(domain.reg_enable(decoded.bits.value(), advance));
        io.backend.mem_offset.connect(idis.imm.bits(11, 0));

        // EX/WB must commit even on the cycle it raises a redirect.
        retire.ready.connect(c.uint(1, 1));
        let wb = Writeback {
            valid: domain.reg_init(c.uint(0, 1)),
            bits: signals::Retire::bind(domain.reg_enable(retire.bits.value(), retire.valid)),
        };
        wb.valid.connect(retire.valid);
        let fp_ctx = if self.0.isa.has_f {
            Some(FpContext {
                dirty: c.wire(Bool),
                fault: domain.reg_init(c.uint(0, 1)),
                fault_epc: idis.pc,
            })
        } else {
            None
        };
        if let Some(is_rvc) = moved.bits.is_rvc {
            is_rvc.connect(idis.is_rvc.expect("compressed instruction flag"));
        }
        let csr = retire::writeback(domain, io, wb, idis.csr_code, fp_ctx, self.0.isa.has_c);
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
        stats! {
            core.middle.throughput("Retire throughput") {
                cycle("core clock cycles") => c.uint(1, 1),
                inst_commit("retired instructions") => io.commit.valid,
                flush("cycles a redirect cancels younger instructions") => redirect,
                ipc("instructions per cycle") => rule(
                    "stat_core_middle_inst_commit / stat_core_middle_cycle", "", 4,
                ),
            }
        }
    }
}
