mod btb;
mod buffer;
mod config;
mod fetch;
mod history;
mod jump;
mod predict;
mod ras;
mod tage;

pub use buffer::InstructionBuffer;
pub use config::{BpuConfig, Direction, TaggedTable, TargetPolicy};
use rtl_common::fabric::{LiteBus, LiteBusShape};

use crate::{CoreConfig, idu::Idu, signals};
use fetch::Fetch;
use nzea::{
    Circuit, Generator,
    Type::{Bool, Clock},
    Value, interface, link,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Predecode {
    Off,
    Jal,
    Pair,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrontendConfig {
    pub buffer: InstructionBuffer,
    pub bpu: Option<BpuConfig>,
}

impl FrontendConfig {
    pub fn validate(self, isa: crate::Isa) -> Result<(), String> {
        self.buffer.validate()?;
        if let Some(bpu) = self.bpu {
            bpu.validate()?;
            nzea_macro::require!(
                !isa.has_c || !bpu.staged,
                "compressed fetch requires single-stage BPU lookup"
            );
        }
        Ok(())
    }
}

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
        self.0.validate().expect("invalid frontend configuration");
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

        let fetched = buffer::instructions(
            self.0.policy.frontend.buffer,
            io.flush.valid,
            *ifu.out,
            *io.out,
        );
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
