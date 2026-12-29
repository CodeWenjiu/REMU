use super::{
    BpuConfig, Direction, TargetPolicy,
    btb::{Btb, index_of},
    reset_pc, tage,
};
use crate::{CoreConfig, signals};
use nzea::{
    Circuit, Generator,
    Type::{Bool, Clock, UInt},
    Value, interface, link, mux_1h, when,
};

interface! {
    pub(super) struct BpuIo(cfg: CoreConfig, geometry: BpuConfig) {
        #[clock]
        clock: Input(Clock),
        #[reset(active_low)]
        reset_n: Input(Bool),
        lookup_pc: Input(UInt(cfg.width())),
        advance: Input(Bool),
        fall_through: Input(UInt(cfg.width())),
        pred_next_pc: Output(UInt(cfg.width())),
        pred_count: Output(UInt(2)),
        update: Input(Valid(signals::BpUpdate(cfg.width(), cfg.policy.frontend.bpu))),
        ras_clear: Input(Bool),
        speculative_history: Input(UInt(geometry.direction.history_bits().max(1))),
        training: Input(UInt(geometry.direction.evidence_bits().max(1))),
        evidence: Output(UInt(geometry.direction.evidence_bits().max(1))),
        late_taken: Output(Bool),
    }
}

pub(super) struct Bpu(pub(super) CoreConfig, pub(super) BpuConfig);

impl Generator for Bpu {
    const NAME: &'static str = "Bpu";
    type Io<'a> = BpuIo<'a>;

    fn parameters(&self) -> (CoreConfig, BpuConfig) {
        (self.0, self.1)
    }

    #[nzea::named]
    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let cfg = self.1;
        let domain = c.current_domain();
        let zero = c.uint(0, 1);
        let valid = io.update.valid;
        let bits = io.update.bits;
        let taken = bits.taken;
        let pc = bits.pc;
        let count = bits.pht_count;
        let jump = if cfg.target_policy == TargetPolicy::Shared {
            zero
        } else {
            !bits
                .conditional
                .expect("split targets require the branch kind")
        };
        let train = valid & !jump;
        let h = cfg.direction.history_bits();
        let history = if cfg.speculative {
            io.speculative_history
        } else if h > 0 {
            let resolved = domain.reg_init(c.uint(0, h));
            when!(train => resolved.connect(resolved.cat(taken).bits(h - 1, 0)));
            resolved
        } else {
            zero
        };
        let shift = self.0.isa.instruction_shift();
        let key = |pc: Value<'a>| pc.bits(pc.width() - 1, shift);
        let address = |pc, past| {
            if let Direction::GShare { history } = cfg.direction {
                tage::index(key(pc), past, history, cfg.entries.ilog2())
                    .cat(c.uint(0, shift))
                    .pad(self.0.width())
            } else {
                pc
            }
        };
        let pht = Pht(self.0, cfg).instantiate(c);
        link! {
            pht.lookup_pc := address(io.lookup_pc, history);
            pht.update_valid := train;
            pht.update_pc := address(pc, io.training);
            pht.update_taken := taken;
            pht.update_count := count;
        }
        let (direction, evidence) = match cfg.direction {
            Direction::Tage { .. } => {
                let (lookup, history, base) = if cfg.staged {
                    (
                        domain.reg_next_init(reset_pc(c, self.0), io.lookup_pc),
                        if cfg.speculative {
                            history
                        } else {
                            domain.reg_next_init(c.uint(0, h), history)
                        },
                        domain.reg_next_init(zero, pht.pred_taken),
                    )
                } else {
                    (io.lookup_pc, history, pht.pred_taken)
                };
                tage::predict(
                    domain,
                    cfg,
                    tage::Inputs {
                        lookup: key(lookup),
                        history,
                        base,
                        resolve: train,
                        pc: key(pc),
                        outcome: taken,
                        count,
                        training: io.training,
                        reset_n: io.reset_n,
                    },
                )
            }
            Direction::GShare { .. } => {
                (pht.pred_taken, domain.reg_next_init(c.uint(0, h), history))
            }
            Direction::Bimodal => (pht.pred_taken, zero),
        };
        io.evidence.connect(evidence);
        io.late_taken
            .connect(if cfg.staged { direction } else { zero });
        let fast = if cfg.staged {
            pht.pred_taken
        } else {
            direction
        };
        let btb = Btb(self.0, cfg).instantiate(c);
        link! {
            btb.lookup_pc := io.lookup_pc;
            btb.update_valid := valid & taken;
            btb.update_jump := jump;
            btb.update_pc := pc;
            btb.update_target := bits.target;
        }
        let use_target = (fast | btb.pred_jump) & btb.pred_hit;
        let stack = cfg
            .ras_depth
            .map(|depth| super::ras::stack(domain, depth, shift, io.update, io.ras_clear));
        btb.update_pop.connect(if stack.is_some() {
            bits.pop.expect("RAS requires a pop indication")
        } else {
            zero
        });
        let n = (cfg.targets / cfg.ways).ilog2();
        let index = |addr| index_of(addr, shift, n, cfg.hash).dont_touch("targetIndex");
        let select = |target, indexed| {
            let transform = |addr| if indexed { index(addr) } else { addr };
            let branch = use_target.mux(target, transform(io.fall_through));
            if let Some((available, link)) = stack {
                (btb.pred_pop & available).mux(transform(link), branch)
            } else {
                branch
            }
        };
        btb.ahead_index.connect(if cfg.ahead {
            let current = domain.reg_next_init(reset_pc(c, self.0), io.lookup_pc);
            io.advance.mux(select(btb.pred_index, true), index(current))
        } else {
            c.uint(0, n)
        });
        io.pred_next_pc
            .connect(select(btb.pred_target, false).dont_touch("prediction"));
        io.pred_count.connect(pht.count);
    }
}

interface! {
    struct PhtIo(w: u32) {
        #[clock]
        clock: Input(Clock),
        #[reset(active_low)]
        reset_n: Input(Bool),
        lookup_pc: Input(UInt(w)),
        pred_taken: Output(Bool),
        count: Output(UInt(2)),
        update_valid: Input(Bool),
        update_pc: Input(UInt(w)),
        update_taken: Input(Bool),
        update_count: Input(UInt(2)),
    }
}

struct Pht(CoreConfig, BpuConfig);

impl Generator for Pht {
    const NAME: &'static str = "Pht";
    type Io<'a> = PhtIo<'a>;

    fn parameters(&self) -> u32 {
        self.0.width()
    }

    #[nzea::named]
    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let entries = self.1.entries;
        let index_bits = entries.ilog2();
        let domain = c.current_domain();
        let zero = c.uint(0, 2);
        let one = c.uint(1, 2);
        let max = c.uint(3, 2);
        let count = io.update_count;
        let up = count.eq(max).mux(max, (count + one).bits(1, 0));
        let down = count.eq(zero).mux(zero, (count - one).bits(1, 0));
        let w_en = domain.reg_next_init(c.uint(0, 1), io.update_valid);
        let shift = self.0.isa.instruction_shift();
        let w_addr = domain.reg_next(io.update_pc.bits(index_bits + shift - 1, shift));
        let w_data = domain.reg_next(io.update_taken.mux(up, down));
        let read = io.lookup_pc.bits(index_bits + shift - 1, shift);
        let prediction = if self.1.pht_regs {
            // Delay writes alongside the registered index to preserve read-first timing.
            let lookup = domain.reg_next_init(c.uint(0, index_bits), read);
            let pending = domain.reg_next_init(c.uint(0, 1), w_en);
            let address = domain.reg_next(w_addr);
            let data = domain.reg_next(w_data);
            let counters = domain.reg(UInt(2).vector(entries));
            when!(pending => counters.at(address).connect(data));
            when!(!io.reset_n => {
                for i in 0..entries {
                    counters.index(i).connect(zero);
                }
            });
            if self.1.ahead {
                let select = (0..entries)
                    .rev()
                    .map(|i| lookup.eq_uint(i.into()).dont_touch("phtSelect"))
                    .reduce(|hi, lo| hi.cat(lo))
                    .unwrap();
                mux_1h(
                    select,
                    &(0..entries).map(|i| counters.index(i)).collect::<Vec<_>>(),
                )
            } else {
                counters.at(lookup)
            }
        } else {
            let table = domain.mem("counters", entries, UInt(2));
            table.writer.write(w_addr, w_data, w_en);
            let row = domain.reg_next(table.reader.read(read, c.uint(1, 1)));
            let written = domain.reg(Bool.vector(entries));
            when!(w_en => written.at(w_addr).connect(c.uint(1, 1)));
            when!(!io.reset_n => {
                for i in 0..entries {
                    written.index(i).connect(c.uint(0, 1));
                }
            });
            domain
                .reg_next_init(c.uint(0, 1), written.at(read))
                .mux(row, zero)
        };
        io.pred_taken.connect(prediction.bit(1));
        io.count.connect(prediction);
    }
}
