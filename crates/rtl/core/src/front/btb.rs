use super::{reg_next, reg_next_init, reset_pc};
use crate::{CoreConfig, TargetPolicy};
use nzea::{
    Circuit, Domain, Generator, Port,
    Type::{Bool, Clock, UInt},
    Value, interface, mux_1h, mux_tree,
};

interface! {
    pub(super) struct BtbIo(w: u32, index_bits: u32) {
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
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

fn stage<'a>(domain: Domain<'a>, piped_fill: bool, name: &str, value: Value<'a>) -> Value<'a> {
    if piped_fill {
        reg_next(domain, name, value)
    } else {
        value
    }
}

pub(super) fn index_of<'a>(pc: Value<'a>, index_bits: u32, hash: bool) -> Value<'a> {
    let low = pc.bits(index_bits + 1, 2);
    if hash {
        low ^ pc.bits(2 * index_bits + 1, index_bits + 2)
    } else {
        low
    }
}

fn tag_of<'a>(pc: Value<'a>, width: u32, index_bits: u32) -> Value<'a> {
    pc.bits(width - 1, index_bits + 2)
}

// Constant +1 as an AND-prefix: the carry into bit j is x[j-1] & ... & x[0].
fn increment<'a>(c: &'a Circuit, name: &str, x: Value<'a>) -> Value<'a> {
    let width = x.width();
    assert!(width >= 2, "increment needs width >= 2");
    let mut scan = x;
    let mut distance = 1;
    let mut level = 0;
    while distance < width {
        let ones = c.uint((1u64 << distance) - 1, width + distance);
        let previous = (scan.cat(c.uint(0, distance)) | ones).bits(width - 1, 0);
        scan = (scan & previous).dont_touch(&format!("{name}Scan{level}"));
        distance <<= 1;
        level += 1;
    }
    let shifted = scan.cat(c.uint(0, 1)).bits(width - 1, 0);
    x ^ (shifted | c.uint(1, width))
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

fn admit<'a>(
    domain: Domain<'a>,
    update_pc: Value<'a>,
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
    let offset = update_pc.bits(offset_bits + 1, 2);
    let signature = offset.bits(offset_bits - 1, index_bits);
    let previous = domain.reg("previous", UInt(offset_bits));
    let resident = domain.reg("resident", UInt(offset_bits - index_bits).vector(entries));
    let budget = domain.reg("budget", UInt(budget_bits).vector(entries));
    let remaining = budget.at(write);
    let refresh = resident.at(write).eq(signature);
    let occupied = valid.at(write);
    let repeated = previous.eq(offset);
    let accept =
        (!occupied | refresh | repeated | remaining.eq(c.uint(0, budget_bits))).node("accept");
    let reload = occupied.mux(
        c.uint(u64::from(protection), budget_bits),
        c.uint(0, budget_bits),
    );
    let decrement = (remaining - c.uint(1, budget_bits)).bits(budget_bits - 1, 0);
    c.when(train, || {
        previous.connect(offset);
        c.when(accept, || resident.at(write).connect(signature));
        budget.at(write).connect(accept.mux(reload, decrement));
    });
    (train & accept).node("admit")
}

impl Generator for Btb {
    const NAME: &'static str = "Btb";

    fn ports(&self) -> Vec<Port<'static>> {
        let index_bits = (self.1.targets / self.1.ways).ilog2();
        BtbIo::ports(self.0.width(), index_bits)
    }

    fn architecture(&self, c: &Circuit) {
        let cfg = &self.1;
        let width = self.0.width();
        let ways = cfg.ways;
        let entries = cfg.targets / ways;
        let index_bits = entries.ilog2();
        let tag_bits = width - index_bits - 2;
        let target_bits = if cfg.compact_target { 12 } else { width - 2 };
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
        let store_index = cfg.compact_target && cfg.ahead && hash && 2 * index_bits <= 11;
        assert!(
            ways >= 1 && ways.is_power_of_two() && entries >= 2 && entries.is_power_of_two(),
            "btb sets must be a power of two >= 2"
        );
        assert!(
            !piped_fill || ways > 1,
            "pipelined fills require a multiway BTB"
        );
        assert!(
            !hash || 2 * index_bits + 2 <= width,
            "hashed BTB index needs at least {} pc bits",
            2 * index_bits + 2
        );
        assert!(
            !cfg.compact_target || conditional,
            "page-relative BTB targets require conditional branches"
        );
        assert!(
            protection == 0 || ways == 1,
            "multiway BTB requires zero protection"
        );

        let io = BtbIo::bind(c);
        let domain = c.domain(io.clock, !io.reset_n);
        let zero = c.uint(0, 1);
        let read_pc = domain.reg_init("readPc", reset_pc(c, self.0));
        let valids: Vec<Value<'_>> = (0..ways)
            .map(|way| domain.reg(&format!("valid{way}"), Bool.vector(entries)))
            .collect();
        c.when(!io.reset_n, || {
            for valid in &valids {
                for index in 0..entries {
                    valid.index(index).connect(zero);
                }
            }
        });
        let tags: Option<Vec<Value<'_>>> = if ways > 1 {
            Some(
                (0..ways)
                    .map(|way| domain.reg(&format!("tags{way}"), UInt(tag_bits).vector(entries)))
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

        let incoming = index_of(io.update_pc, index_bits, hash);
        let incoming_tag = tag_of(io.update_pc, width, index_bits);
        let write = stage(domain, piped_fill, "fillIndex", incoming);
        let update_tag = stage(domain, piped_fill, "fillTag", incoming_tag);
        let update_target = if cfg.compact_target {
            // A B-immediate spans at most half an 8 KiB region. PC bit 12 gives the direction of a crossing.
            let crossing = io.update_pc.bit(13) ^ io.update_target.bit(13);
            let offset = if store_index {
                io.update_target.bits(12, index_bits + 2).cat(index_of(
                    io.update_target,
                    index_bits,
                    hash,
                ))
            } else {
                io.update_target.bits(12, 2)
            };
            crossing.cat(offset)
        } else {
            io.update_target.bits(target_bits + 1, 2)
        };

        let enables: Vec<Value<'_>> = if ways == 1 {
            let enable = if protection > 0 {
                admit(
                    domain,
                    io.update_pc,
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
            let victim = domain.reg("victim", UInt(way_bits).vector(entries));
            let selected_way = victim.at(write);
            let commit = if piped_fill {
                reg_next_init(domain, "commit", zero, train_target)
            } else {
                train_target
            };
            let same_set = incoming.eq(write);
            let same_tag = incoming_tag.eq(update_tag);
            let writes: Vec<Value<'_>> = (0..ways)
                .map(|way| c.wire(&format!("wayWrite{way}"), Bool))
                .collect();
            let matches: Vec<Value<'_>> = (0..ways)
                .map(|way| {
                    let hit = valids[way as usize].at(incoming)
                        & directory[way as usize].at(incoming).eq(incoming_tag);
                    if piped_fill {
                        let forward = same_set & writes[way as usize];
                        reg_next_init(
                            domain,
                            &format!("wayMatch{way}"),
                            zero,
                            forward.mux(same_tag, hit),
                        )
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
            c.when(commit & replace, || victim.at(write).connect(successor));
            c.when(!io.reset_n, || {
                for index in 0..entries {
                    victim.index(index).connect(c.uint(0, way_bits));
                }
            });
            for way in 0..ways {
                let chosen = selected_way.eq(c.uint(u64::from(way), way_bits));
                writes[way as usize].connect(commit & (matches[way as usize] | (replace & chosen)));
                c.when(writes[way as usize], || {
                    directory[way as usize].at(write).connect(update_tag)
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
            "fillData",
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
            index_of(io.lookup_pc, index_bits, hash)
        };
        let selected_index = if cfg.ahead {
            reg_next(domain, "selectedIndex", read_index)
        } else {
            index_of(read_pc, index_bits, hash)
        };
        let right_set = if cfg.ahead {
            selected_index.eq(index_of(read_pc, index_bits, hash))
        } else {
            c.uint(1, 1)
        };
        let row_select = if cfg.ahead && ways > 1 && !use_regs {
            let rows: Vec<Value<'_>> = (0..entries)
                .rev()
                .map(|index| {
                    read_index
                        .eq(c.uint(u64::from(index), index_bits))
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
        let lookup_tag = tag_of(read_pc, width, index_bits);
        let delayed = use_regs && (ways == 1 || early_restart);

        let mut banks: Vec<(Value<'_>, Value<'_>)> = Vec::with_capacity(ways as usize);
        for way in 0..ways {
            let enable = enables[way as usize];
            let valid = valids[way as usize];
            c.when(enable & io.reset_n, || {
                valid.at(write).connect(c.uint(1, 1))
            });
            let read_valid = if delayed {
                let previous = domain.reg(&format!("previousValid{way}"), Bool.vector(entries));
                for j in 0..entries {
                    previous.index(j).connect(valid.index(j) & io.reset_n);
                }
                previous.at(selected_index)
            } else {
                reg_next_init(
                    domain,
                    &format!("readValid{way}"),
                    zero,
                    valid.at(read_index),
                )
            };
            let entry = if use_regs {
                let rows = domain.reg(&format!("rows{way}"), UInt(entry_bits).vector(entries));
                let pending = domain.reg_init(&format!("pending{way}"), zero);
                let address = domain.reg(&format!("address{way}"), UInt(index_bits));
                let payload_reg = domain.reg(&format!("payload{way}"), UInt(entry_bits));
                pending.connect(enable);
                address.connect(write);
                payload_reg.connect(data);
                c.when(pending, || rows.at(address).connect(payload_reg));
                rows.at(selected_index)
            } else {
                let table = domain.mem(&format!("table{way}"), entries, UInt(entry_bits));
                table.writer.write(write, data, enable);
                // Sample the async read before the concurrent write so a collision returns the old row.
                let read_entry = domain.reg(&format!("readEntry{way}"), UInt(entry_bits));
                read_entry.connect(table.reader.read(read_index, c.uint(1, 1)));
                read_entry
            };
            let matched = match tags.as_ref() {
                Some(directory) if delayed => {
                    let previous_tag = reg_next(
                        domain,
                        &format!("previousTag{way}"),
                        directory[way as usize].at(write),
                    );
                    let hits: Vec<Value<'_>> = (0..entries)
                        .map(|j| {
                            let replaced = reg_next_init(
                                domain,
                                &format!("replaced{way}_{j}"),
                                zero,
                                enable & write.eq(c.uint(u64::from(j), index_bits)),
                            );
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
                                    mux_1h(c, select, &values)
                                }
                                None => directory[way as usize].at(read_index),
                            };
                            reg_next(domain, &format!("storedTag{way}"), row)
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
            mux_1h(c, select, &values)
        };
        let stored_target = if cfg.compact_target {
            let page = read_pc.bits(width - 1, 13);
            let next = increment(c, "nextPage", page);
            let inverted = !page;
            let prev = !increment(c, "prevPage", inverted);
            let adjacent = read_pc.bit(12).mux(next, prev).dont_touch("adjacent");
            let high = entry.bit(11).mux(adjacent, page);
            let offset = if store_index {
                let low =
                    entry.bits(index_bits - 1, 0) ^ entry.bits(2 * index_bits - 1, index_bits);
                entry.bits(10, index_bits).cat(low)
            } else {
                entry.bits(10, 0)
            };
            high.cat(offset).cat(c.uint(0, 2))
        } else {
            entry.bits(target_bits - 1, 0).cat(c.uint(0, 2))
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
                        let target = row.bits(used - 1, 0).cat(c.uint(0, 2));
                        index_of(target, index_bits, hash).dont_touch(&format!("predIndex{way}"))
                    })
                    .collect();
                mux_1h(c, select, &indices)
            } else {
                index_of(stored_target, index_bits, hash)
            }
        } else {
            c.uint(0, index_bits)
        };
        io.pred_index.connect(pred_index);
        io.pred_pop.connect(if separate_returns {
            super::ras::return_hit(
                domain,
                cfg.return_entries,
                io.lookup_pc,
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
