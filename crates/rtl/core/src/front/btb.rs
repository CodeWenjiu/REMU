use super::reset_pc;
use crate::{CoreConfig, TargetPolicy};
use nzea::{
    Circuit, Domain, Generator,
    Type::{Bool, Clock, UInt},
    Value, interface, mux_1h, mux_tree, when,
};
use rtl_common::arith::prefix_increment;

interface! {
    pub(super) struct BtbIo(w: u32, index_bits: u32) {
        #[clock]
        clock: Input(Clock),
        #[reset(active_low)]
        reset_n: Input(Bool),
        lookup_pc: Input(UInt(w)),
        ahead_index: Input(UInt(index_bits)),
        pred_index: Output(UInt(index_bits)),
        pred_hit: Output(Bool),
        pred_target: Output(UInt(w)),
        pred_jump: Output(Bool),
        pred_pop: Output(Bool),
        update_jump: Input(Bool),
        update_valid: Input(Bool),
        update_pc: Input(UInt(w)),
        update_target: Input(UInt(w)),
        update_pop: Input(Bool),
    }
}

pub(super) struct Btb(pub(super) CoreConfig, pub(super) crate::BpuConfig);

fn stage<'a>(domain: Domain<'a>, piped_fill: bool, value: Value<'a>) -> Value<'a> {
    if piped_fill {
        domain.reg_next(value)
    } else {
        value
    }
}

pub(super) fn index_of<'a>(pc: Value<'a>, shift: u32, index_bits: u32, hash: bool) -> Value<'a> {
    let low = pc.bits(index_bits + shift - 1, shift);
    if hash {
        low ^ pc.bits(2 * index_bits + shift - 1, index_bits + shift)
    } else {
        low
    }
}

fn tag_tree<'a>(mut parts: Vec<Value<'a>>) -> Value<'a> {
    while parts.len() > 1 {
        let next: Vec<Value<'a>> = parts
            .chunks(2)
            .map(|pair| {
                let folded = if pair.len() == 1 {
                    pair[0]
                } else {
                    pair[0] & pair[1]
                };
                folded.dont_touch("tagTree")
            })
            .collect();
        parts = next;
    }
    parts[0]
}

fn tag_match<'a>(stored: Value<'a>, lookup: Value<'a>, tag_bits: u32, use_regs: bool) -> Value<'a> {
    let group_bits = if use_regs { 3 } else { 4 };
    let groups: Vec<Value<'a>> = (0..tag_bits)
        .step_by(group_bits as usize)
        .map(|lo| {
            let hi = (lo + group_bits - 1).min(tag_bits - 1);
            stored
                .bits(hi, lo)
                .eq(lookup.bits(hi, lo))
                .dont_touch("tagGroup")
        })
        .collect();
    if use_regs {
        groups
            .into_iter()
            .reduce(|a, b| a & b)
            .expect("tag has at least one bit")
    } else {
        tag_tree(groups)
    }
}

struct Admission {
    entries: u32,
    index_bits: u32,
    protection: u32,
}

#[nzea::named]
fn admit<'a>(
    domain: Domain<'a>,
    key: Value<'a>,
    write: Value<'a>,
    valid: Value<'a>,
    admission: Admission,
    train: Value<'a>,
) -> Value<'a> {
    let c = domain.circuit();
    let Admission {
        entries,
        index_bits,
        protection,
    } = admission;
    let offset_bits = 10.max(index_bits + 1);
    let budget_bits = u32::BITS - protection.leading_zeros();
    let offset = key.bits(offset_bits - 1, 0);
    let signature = offset.bits(offset_bits - 1, index_bits);
    let previous = domain.reg(UInt(offset_bits));
    let resident = domain.reg(UInt(offset_bits - index_bits).vector(entries));
    let budget = domain.reg(UInt(budget_bits).vector(entries));
    let remaining = budget.at(write);
    let refresh = resident.at(write).eq(signature);
    let occupied = valid.at(write);
    let repeated = previous.eq(offset);
    let accept = (!occupied | refresh | repeated | remaining.eq_uint(0)).node("accept");
    let reload = occupied.mux(
        c.uint(u64::from(protection), budget_bits),
        c.uint(0, budget_bits),
    );
    let decrement = (remaining - c.uint(1, budget_bits)).bits(budget_bits - 1, 0);
    when!(train => {
        previous.connect(offset);
        when!(accept => resident.at(write).connect(signature));
        budget.at(write).connect(accept.mux(reload, decrement));
    });
    (train & accept).node("admit")
}

impl Generator for Btb {
    const NAME: &'static str = "Btb";
    type Io<'a> = BtbIo<'a>;

    fn parameters(&self) -> (u32, u32) {
        let index_bits = (self.1.targets / self.1.ways).ilog2();
        (self.0.width(), index_bits)
    }

    #[nzea::named]
    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let cfg = &self.1;
        let width = self.0.width();
        let ways = cfg.ways;
        let entries = cfg.targets / ways;
        let index_bits = entries.ilog2();
        let shift = self.0.isa.instruction_shift();
        let tag_bits = width - index_bits - shift;
        let offset_bits = 13 - shift;
        let target_bits = if cfg.compact_target {
            offset_bits + 1
        } else {
            width - shift
        };
        let piped_fill = cfg.piped_fill;
        let early_restart = cfg.early_restart;
        let use_regs = cfg.btb_regs;
        let hash = cfg.hash;
        let separate_returns = cfg.return_entries > 0;
        let stored_pop = cfg.ras_depth.is_some() && !separate_returns;
        let protection = cfg.protection;
        let split = cfg.target_policy == TargetPolicy::Split;
        let conditional = cfg.target_policy == TargetPolicy::Conditional;
        // XOR is reversible while both index fields fit in the offset. Store the next set in place of the low bits.
        let store_index = cfg.compact_target && cfg.ahead && hash && 2 * index_bits <= offset_bits;
        assert!(
            !hash || 2 * index_bits + shift <= width,
            "hashed BTB index needs at least {} pc bits",
            2 * index_bits + shift
        );

        let domain = c.current_domain();
        let zero = c.uint(0, 1);
        let read_pc = domain.reg_init(reset_pc(c, self.0));
        let valids: Vec<Value<'_>> = (0..ways)
            .map(|_| domain.reg(Bool.vector(entries)))
            .collect();
        when!(!io.reset_n => {
            for valid in &valids {
                for index in 0..entries {
                    valid.index(index).connect(zero);
                }
            }
        });
        let tags: Option<Vec<Value<'_>>> = if ways > 1 {
            Some(
                (0..ways)
                    .map(|way| {
                        domain.reg_named(&format!("tags{way}"), UInt(tag_bits).vector(entries))
                    })
                    .collect(),
            )
        } else {
            None
        };
        let tag_in_entry = if ways == 1 { tag_bits } else { 0 };
        let entry_bits = tag_in_entry + target_bits + u32::from(stored_pop) + u32::from(split);
        let train_target = if conditional {
            io.update_valid & !io.update_jump
        } else {
            io.update_valid
        };

        let index = |pc| index_of(pc, shift, index_bits, hash);
        let tag = |pc: Value<'a>| pc.bits(width - 1, index_bits + shift);
        let incoming = index(io.update_pc);
        let incoming_tag = tag(io.update_pc);
        let write = stage(domain, piped_fill, incoming);
        let update_tag = stage(domain, piped_fill, incoming_tag);
        let update_target = if cfg.compact_target {
            // A B-immediate spans at most half an 8 KiB region. PC bit 12 gives the direction of a crossing.
            let crossing = io.update_pc.bit(13) ^ io.update_target.bit(13);
            let offset = if store_index {
                io.update_target
                    .bits(12, index_bits + shift)
                    .cat(index(io.update_target))
            } else {
                io.update_target.bits(12, shift)
            };
            crossing.cat(offset)
        } else {
            io.update_target.bits(width - 1, shift)
        };

        let enables: Vec<Value<'_>> = if ways == 1 {
            let enable = if protection > 0 {
                admit(
                    domain,
                    io.update_pc.bits(width - 1, shift),
                    write,
                    valids[0],
                    Admission {
                        entries,
                        index_bits,
                        protection,
                    },
                    train_target,
                )
            } else {
                train_target
            };
            vec![enable]
        } else {
            let directory = tags.as_ref().expect("multiway BTB has a tag directory");
            let way_bits = ways.ilog2();
            let victim = domain.reg(UInt(way_bits).vector(entries));
            let selected_way = victim.at(write);
            let commit = if piped_fill {
                domain.reg_next_init(zero, train_target)
            } else {
                train_target
            };
            let same_set = incoming.eq(write);
            let same_tag = incoming_tag.eq(update_tag);
            let writes: Vec<Value<'_>> = (0..ways).map(|_| c.wire(Bool)).collect();
            let matches: Vec<Value<'_>> = (0..ways)
                .map(|way| {
                    let hit = valids[way as usize].at(incoming)
                        & directory[way as usize].at(incoming).eq(incoming_tag);
                    if piped_fill {
                        let forward = same_set & writes[way as usize];
                        domain.reg_next_init(zero, forward.mux(same_tag, hit))
                    } else {
                        hit
                    }
                })
                .collect();
            let replace = !matches
                .iter()
                .copied()
                .reduce(|a, b| a | b)
                .expect("multiway BTB has ways");
            let successor = (selected_way + c.uint(1, way_bits)).bits(way_bits - 1, 0);
            when!(commit & replace => victim.at(write).connect(successor));
            when!(!io.reset_n => {
                for index in 0..entries {
                    victim.index(index).connect(c.uint(0, way_bits));
                }
            });
            for way in 0..ways {
                let chosen = selected_way.eq_uint(u64::from(way));
                writes[way as usize].connect(commit & (matches[way as usize] | (replace & chosen)));
                when!(writes[way as usize] => {
                    directory[way as usize].at(write).connect(update_tag);
                });
            }
            writes
        };

        let payload = if ways == 1 {
            update_tag.cat(update_target)
        } else {
            update_target
        };
        let tagged_target = if stored_pop {
            io.update_pop.cat(payload)
        } else {
            payload
        };
        let data = stage(
            domain,
            piped_fill,
            if split {
                io.update_jump.cat(tagged_target)
            } else {
                tagged_target
            },
        );
        read_pc.connect(io.lookup_pc);

        let read_index = if cfg.ahead {
            io.ahead_index
        } else {
            index(io.lookup_pc)
        };
        let selected_index = if cfg.ahead {
            domain.reg_next(read_index)
        } else {
            index(read_pc)
        };
        let right_set = if cfg.ahead {
            selected_index.eq(index(read_pc))
        } else {
            c.uint(1, 1)
        };
        let row_select = if cfg.ahead && ways > 1 && !use_regs {
            let rows: Vec<Value<'_>> = (0..entries)
                .rev()
                .map(|index| {
                    read_index
                        .eq_uint(u64::from(index))
                        .dont_touch(&format!("rowSelect{index}"))
                })
                .collect();
            Some(
                rows.into_iter()
                    .reduce(|high, low| high.cat(low))
                    .expect("BTB has at least one entry"),
            )
        } else {
            None
        };
        let lookup_tag = tag(read_pc);
        let delayed = use_regs && (ways == 1 || early_restart);

        let mut banks: Vec<(Value<'_>, Value<'_>)> = Vec::with_capacity(ways as usize);
        for way in 0..ways {
            let _scope = c.name_scope(&format!("way{way}"));
            let enable = enables[way as usize];
            let valid = valids[way as usize];
            when!(enable & io.reset_n => valid.at(write).connect(c.uint(1, 1)));
            let read_valid = if delayed {
                let previous = domain.reg(Bool.vector(entries));
                for j in 0..entries {
                    previous.index(j).connect(valid.index(j) & io.reset_n);
                }
                previous.at(selected_index)
            } else {
                domain.reg_next_init(zero, valid.at(read_index))
            };
            let entry = if use_regs {
                let rows = domain.reg(UInt(entry_bits).vector(entries));
                let pending = domain.reg_init(zero);
                let address = domain.reg(UInt(index_bits));
                let payload_reg = domain.reg(UInt(entry_bits));
                pending.connect(enable);
                address.connect(write);
                payload_reg.connect(data);
                when!(pending => rows.at(address).connect(payload_reg));
                rows.at(selected_index)
            } else {
                let table = domain.mem(&format!("table{way}"), entries, UInt(entry_bits));
                table.writer.write(write, data, enable);
                // Sample the async read before the concurrent write so a collision returns the old row.
                let read_entry = domain.reg(UInt(entry_bits));
                read_entry.connect(table.reader.read(read_index, c.uint(1, 1)));
                read_entry
            };
            let matched = match tags.as_ref() {
                Some(directory) if delayed => {
                    let previous_tag = domain.reg_next(directory[way as usize].at(write));
                    let hits: Vec<Value<'_>> = (0..entries)
                        .map(|j| {
                            let replaced =
                                domain.reg_next_init(zero, enable & write.eq_uint(u64::from(j)));
                            replaced.mux(
                                previous_tag.eq(lookup_tag),
                                directory[way as usize].index(j).eq(lookup_tag),
                            )
                        })
                        .collect();
                    mux_tree(selected_index, &hits)
                }
                _ => {
                    let stored_tag = match tags.as_ref() {
                        Some(directory) => {
                            let row = match row_select {
                                Some(select) => {
                                    let values: Vec<Value<'_>> = (0..entries)
                                        .map(|index| directory[way as usize].index(index))
                                        .collect();
                                    mux_1h(select, &values)
                                }
                                None => directory[way as usize].at(read_index),
                            };
                            domain.reg_next(row)
                        }
                        None => entry.bits(tag_bits + target_bits - 1, target_bits),
                    };
                    tag_match(stored_tag, lookup_tag, tag_bits, use_regs)
                }
            };
            banks.push((read_valid & right_set & matched, entry));
        }

        let hit = banks
            .iter()
            .map(|&(hit, _)| hit)
            .reduce(|a, b| a | b)
            .expect("BTB has at least one set");
        let select = banks
            .iter()
            .rev()
            .map(|&(hit, _)| hit)
            .reduce(|hi, lo| hi.cat(lo))
            .expect("BTB has at least one way");
        let entry = if ways == 1 {
            banks[0].1
        } else {
            let values: Vec<Value<'_>> = banks.iter().map(|&(_, entry)| entry).collect();
            mux_1h(select, &values)
        };
        let stored_target = if cfg.compact_target {
            let page = read_pc.bits(width - 1, 13);
            let next = prefix_increment("nextPage", page);
            let inverted = !page;
            let prev = !prefix_increment("prevPage", inverted);
            let adjacent = read_pc.bit(12).mux(next, prev).dont_touch("adjacent");
            let high = entry.bit(offset_bits).mux(adjacent, page);
            let offset = if store_index {
                let low =
                    entry.bits(index_bits - 1, 0) ^ entry.bits(2 * index_bits - 1, index_bits);
                entry.bits(offset_bits - 1, index_bits).cat(low)
            } else {
                entry.bits(offset_bits - 1, 0)
            };
            high.cat(offset).cat(c.uint(0, shift))
        } else {
            entry.bits(target_bits - 1, 0).cat(c.uint(0, shift))
        };
        io.pred_jump.connect(if split {
            entry.bit(entry_bits - 1)
        } else {
            zero
        });
        io.pred_hit.connect(hit);
        io.pred_target.connect(stored_target);
        let pred_index = if cfg.ahead {
            if store_index {
                entry.bits(index_bits - 1, 0)
            } else if ways > 1 && hash && !cfg.compact_target {
                let used = 2 * index_bits;
                let indices: Vec<Value<'_>> = banks
                    .iter()
                    .enumerate()
                    .map(|(way, &(_, row))| {
                        let target = row.bits(used - 1, 0).cat(c.uint(0, shift));
                        index(target).dont_touch(&format!("predIndex{way}"))
                    })
                    .collect();
                mux_1h(select, &indices)
            } else {
                index(stored_target)
            }
        } else {
            c.uint(0, index_bits)
        };
        io.pred_index.connect(pred_index);
        io.pred_pop.connect(if separate_returns {
            super::ras::return_hit(
                domain,
                cfg.return_entries,
                shift,
                read_pc,
                io.update_pc,
                io.update_valid & io.update_pop,
                io.reset_n,
            )
        } else if stored_pop {
            hit & entry.bit(entry_bits - 1 - u32::from(split))
        } else {
            zero
        });
    }
}
