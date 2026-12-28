use super::{
    BpuConfig, Direction, TargetPolicy,
    btb::{Btb, BtbIo, index_of},
    reg_next, reg_next_init, reset_pc, tage,
};
use crate::{CoreConfig, signals};
use nzea::{
    Circuit, Generator, Port,
    Type::{Bool, Clock, UInt},
    interface, mux_1h,
};

interface! {
    pub(super) struct BpuIo(cfg: CoreConfig, geometry: BpuConfig) {
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        lookup_pc: Input(UInt(cfg.width())),
        advance: Input(Bool),
        fall_through: Input(UInt(cfg.width())),
        pred_next_pc: Output(UInt(cfg.width())),
        pred_count: Output(UInt(2)),
        update: Input(signals::bp_update(cfg)),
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

    fn ports(&self) -> Vec<Port<'static>> {
        BpuIo::ports(self.0, self.1)
    }

    fn architecture(&self, c: &Circuit) {
        let io = BpuIo::bind(c);
        let cfg = self.1;
        let domain = c.domain(io.clock, !io.reset_n);
        let zero = c.uint(0, 1);
        let valid = io.update.field("valid");
        let bits = io.update.field("bits");
        let taken = bits.field("taken");
        let pc = bits.field("pc");
        let count = bits.field("pht_count");
        let jump = if cfg.target_policy == TargetPolicy::Shared {
            zero
        } else {
            !bits.field("conditional")
        };
        let train = valid & !jump;
        let h = cfg.direction.history_bits();
        let history = if cfg.speculative {
            io.speculative_history
        } else if h > 0 {
            let resolved = domain.reg_init("resolved", c.uint(0, h));
            c.when(train, || {
                resolved.connect(resolved.cat(taken).bits(h - 1, 0))
            });
            resolved
        } else {
            zero
        };
        let address = |pc, past| {
            if let Direction::GShare { history } = cfg.direction {
                tage::index(pc, past, history, cfg.entries.ilog2())
                    .cat(c.uint(0, 2))
                    .pad(self.0.width())
            } else {
                pc
            }
        };
        let pht = PhtIo::instance(&c.instance("pht", &Pht(self.0.width(), cfg).define(c)));
        pht.clock.connect(io.clock);
        pht.reset_n.connect(io.reset_n);
        pht.lookup_pc.connect(address(io.lookup_pc, history));
        pht.update_valid.connect(train);
        pht.update_pc.connect(address(pc, io.training));
        pht.update_taken.connect(taken);
        pht.update_count.connect(count);
        let (direction, evidence) = match cfg.direction {
            Direction::Tage { .. } => {
                let (lookup, history, base) = if cfg.staged {
                    (
                        reg_next_init(domain, "taggedPc", reset_pc(c, self.0), io.lookup_pc),
                        if cfg.speculative {
                            history
                        } else {
                            reg_next_init(domain, "taggedHistory", c.uint(0, h), history)
                        },
                        reg_next_init(domain, "taggedBase", zero, pht.pred_taken),
                    )
                } else {
                    (io.lookup_pc, history, pht.pred_taken)
                };
                tage::predict(
                    domain,
                    cfg,
                    tage::Inputs {
                        lookup,
                        history,
                        base,
                        resolve: train,
                        pc,
                        outcome: taken,
                        count,
                        training: io.training,
                        reset_n: io.reset_n,
                    },
                )
            }
            Direction::GShare { .. } => (
                pht.pred_taken,
                reg_next_init(domain, "past", c.uint(0, h), history),
            ),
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
        let btb = BtbIo::instance(&c.instance("btb", &Btb(self.0, cfg).define(c)));
        btb.clock.connect(io.clock);
        btb.reset_n.connect(io.reset_n);
        btb.lookup_pc.connect(io.lookup_pc);
        btb.update_valid.connect(valid & taken);
        btb.update_jump.connect(jump);
        btb.update_pc.connect(pc);
        btb.update_target.connect(bits.field("target"));
        let use_target = (fast | btb.pred_jump) & btb.pred_hit;
        let stack = cfg
            .ras_depth
            .map(|depth| super::ras::stack(domain, depth, io.update, io.ras_clear));
        btb.update_pop.connect(if stack.is_some() {
            bits.field("pop")
        } else {
            zero
        });
        let n = (cfg.targets / cfg.ways).ilog2();
        let index = |addr| index_of(addr, n, cfg.hash).dont_touch("targetIndex");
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
            let current = reg_next_init(domain, "current", reset_pc(c, self.0), io.lookup_pc);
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
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        lookup_pc: Input(UInt(w)),
        pred_taken: Output(Bool),
        count: Output(UInt(2)),
        update_valid: Input(Bool),
        update_pc: Input(UInt(w)),
        update_taken: Input(Bool),
        update_count: Input(UInt(2)),
    }
}

struct Pht(u32, BpuConfig);

impl Generator for Pht {
    const NAME: &'static str = "Pht";

    fn ports(&self) -> Vec<Port<'static>> {
        PhtIo::ports(self.0)
    }

    fn architecture(&self, c: &Circuit) {
        let io = PhtIo::bind(c);
        let entries = self.1.entries;
        let index_bits = entries.ilog2();
        let domain = c.domain(io.clock, !io.reset_n);
        let zero = c.uint(0, 2);
        let one = c.uint(1, 2);
        let max = c.uint(3, 2);
        let count = io.update_count;
        let up = count.eq(max).mux(max, (count + one).bits(1, 0));
        let down = count.eq(zero).mux(zero, (count - one).bits(1, 0));
        let w_en = reg_next_init(domain, "wEn", c.uint(0, 1), io.update_valid);
        let w_addr = reg_next(domain, "wAddr", io.update_pc.bits(index_bits + 1, 2));
        let w_data = reg_next(domain, "wData", io.update_taken.mux(up, down));
        let read = io.lookup_pc.bits(index_bits + 1, 2);
        let prediction = if self.1.pht_regs {
            // Delay writes alongside the registered index to preserve read-first timing.
            let lookup = reg_next_init(domain, "lookup", c.uint(0, index_bits), read);
            let pending = reg_next_init(domain, "pending", c.uint(0, 1), w_en);
            let address = reg_next(domain, "address", w_addr);
            let data = reg_next(domain, "data", w_data);
            let counters = domain.reg("counters", UInt(2).vector(entries));
            c.when(pending, || counters.at(address).connect(data));
            c.when(!io.reset_n, || {
                for i in 0..entries {
                    counters.index(i).connect(zero);
                }
            });
            if self.1.ahead {
                let select = (0..entries)
                    .rev()
                    .map(|i| {
                        lookup
                            .eq(c.uint(i.into(), index_bits))
                            .dont_touch("phtSelect")
                    })
                    .reduce(|hi, lo| hi.cat(lo))
                    .unwrap();
                mux_1h(
                    c,
                    select,
                    &(0..entries).map(|i| counters.index(i)).collect::<Vec<_>>(),
                )
            } else {
                counters.at(lookup)
            }
        } else {
            let table = domain.mem("counters", entries, UInt(2));
            table.writer.write(w_addr, w_data, w_en);
            let row = reg_next(domain, "row", table.reader.read(read, c.uint(1, 1)));
            let written = domain.reg("written", Bool.vector(entries));
            c.when(w_en, || written.at(w_addr).connect(c.uint(1, 1)));
            c.when(!io.reset_n, || {
                for i in 0..entries {
                    written.index(i).connect(c.uint(0, 1));
                }
            });
            reg_next_init(domain, "readTrained", c.uint(0, 1), written.at(read)).mux(row, zero)
        };
        io.pred_taken.connect(prediction.bit(1));
        io.count.connect(prediction);
    }
}
