use crate::{CoreConfig, back::int::AluStyle, signals};
use nzea::{
    Circuit, Decoupled, Domain, Field, Generator, Port,
    Type::{self, Bool, Bundle, Clock, UInt},
    Value, interface, mux_1h, mux_case, mux_tree, prefix_add, valid,
};
use rtl_common::fabric::AddrRange;

const LOAD_BITS: u32 = 5;
const LOAD_TAGS: u32 = 1 << LOAD_BITS;
const TAG_WIDTH: u32 = LOAD_BITS + 1;
const STORE_TAG: u64 = 1 << LOAD_BITS;
const MAX_STORES: u64 = 32;
const COUNT_WIDTH: u32 = u64::BITS - MAX_STORES.leading_zeros();
const BUS_ID_WIDTH: u32 = 1;

fn offset_width(width: u32) -> u32 {
    (width / 8).ilog2()
}

fn mem_face(cfg: CoreConfig) -> Type {
    let issue = Bundle(vec![
        Field::aligned("valid", Bool),
        Field::aligned("first", Bool),
        Field::aligned("bits", signals::moved(cfg)),
    ]);
    Bundle(vec![
        Field::aligned("issue", issue),
        Field::flipped("done", Bool),
        Field::flipped("result", signals::result(cfg.width())),
        Field::flipped("slotRelease", Bool),
    ])
}

fn queue_face(cfg: CoreConfig) -> Type {
    let width = cfg.width();
    let policy = cfg.policy;
    let response = Bundle(vec![
        Field::aligned("tag", UInt(TAG_WIDTH)),
        Field::aligned("data", UInt(width)),
    ]);
    let mut fields = vec![Field::aligned("reqTag", UInt(TAG_WIDTH))];
    if !policy.lsu_format_in_lsu && policy.lsq_depth > 0 {
        fields.push(Field::aligned("offset", UInt(offset_width(width))));
    }
    fields.extend([
        Field::aligned("resp", valid(response)),
        Field::flipped("canAccept", Bool),
        Field::flipped("flushRisk", Bool),
        Field::flipped("irrevocable", Bool),
    ]);
    if policy.store_buffer_depth > 0 {
        fields.extend([
            Field::aligned("storePush", Bool),
            Field::flipped("commitStore", Bool),
        ]);
    }
    fields.push(Field::flipped("flush", Bool));
    Bundle(fields)
}

interface! {
    pub struct MemPathIo(cfg: CoreConfig) {
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        path: Input(mem_face(cfg)),
        queue: Output(queue_face(cfg)),
        dbus: Output(rtl_common::signals::dbus(cfg.width())),
        drained: Output(Bool),
    }
}

fn write_strobe<'a>(c: &'a Circuit, stores: Value<'a>, offset: Value<'a>) -> Value<'a> {
    let lanes = 1u32 << offset.width();
    let masks: Vec<_> = (0..stores.width())
        .map(|size| {
            let bytes = 1u32 << size;
            let mask = (1u64 << bytes) - 1;
            let choices: Vec<_> = (0..lanes)
                .map(|i| c.uint(mask << (i & !(bytes - 1)), lanes))
                .collect();
            mux_tree(offset, &choices)
        })
        .collect();
    mux_1h(c, stores, &masks)
}

fn load_mask<'a>(c: &'a Circuit, op: Value<'a>, offset: Value<'a>) -> Value<'a> {
    let lanes = 1u32 << offset.width();
    let width = lanes * 8;
    let strobe = |bytes: u32| {
        let mask = (1u64 << bytes) - 1;
        let choices: Vec<_> = (0..lanes)
            .map(|i| c.uint(mask << (i & !(bytes - 1)), lanes))
            .collect();
        mux_tree(offset, &choices)
    };
    let byte = strobe(1);
    let half = strobe(2);
    let word = strobe(4);
    let zero = c.uint(0, lanes);
    let byte_sel = op.bit(0) | op.bit(3);
    let half_sel = op.bit(1) | op.bit(4);
    let word_sel = if width == 64 {
        op.bit(2) | op.bit(10)
    } else {
        op.bit(2)
    };
    let mask = byte_sel.mux(byte, zero) | half_sel.mux(half, zero) | word_sel.mux(word, zero);
    if width == 64 {
        let double = c.uint((1u64 << lanes) - 1, lanes);
        mask | op.bit(8).mux(double, zero)
    } else {
        mask
    }
}

pub(super) fn load_word<'a>(
    c: &'a Circuit,
    data: Value<'a>,
    offset: Value<'a>,
    op: Value<'a>,
) -> Value<'a> {
    let width = data.width();
    let lane = |bits: u32| {
        if bits == width {
            return data;
        }
        let index = offset.bits(offset.width() - 1, (bits / 8).ilog2());
        let choices: Vec<_> = (0..width / bits)
            .map(|i| data.bits((i + 1) * bits - 1, i * bits))
            .collect();
        mux_tree(index, &choices)
    };
    let byte = lane(8);
    let half = lane(16);
    let word = lane(32);
    let signed = |x: Value<'a>| x.as_sint().pad(width).as_uint();
    let loads = [
        signed(byte),
        signed(half),
        signed(word),
        byte.pad(width),
        half.pad(width),
    ];
    let common = mux_1h(c, op.bits(4, 0), &loads);
    if width == 64 {
        common | mux_1h(c, op.bit(10).cat(op.bit(8)), &[data, word.pad(width)])
    } else {
        common
    }
}

fn track_loads<'a>(
    domain: Domain<'a>,
    next_tag: Value<'a>,
    tag_busy: Value<'a>,
    allocate: Value<'a>,
    advance: Value<'a>,
    load_response: Value<'a>,
    returned: Value<'a>,
) -> Value<'a> {
    let c = domain.circuit();
    let outstanding = domain.reg_init("outstanding", c.uint(0, LOAD_TAGS));
    let pending = domain.reg_init("pendingLoads", c.uint(0, 1));
    let select = c.uint(1, LOAD_TAGS).shl_fixed(next_tag);
    let released = load_response.pad(LOAD_TAGS).shl_fixed(returned);
    let remaining = outstanding & !released;
    outstanding.connect(remaining | allocate.mux(select, c.uint(0, LOAD_TAGS)));
    pending.connect(allocate | remaining.or_reduce());

    // Rotate the bitmap so the current decode tests the successor, including 31 -> 0.
    let successors = outstanding.bit(0).cat(outstanding.bits(LOAD_TAGS - 1, 1));
    let successor_busy = (select & successors).or_reduce();
    let successor = (next_tag + c.uint(1, LOAD_BITS)).bits(LOAD_BITS - 1, 0);
    c.when(advance, || next_tag.connect(successor));
    tag_busy.connect(advance.mux(
        successor_busy & !(load_response & returned.eq(successor)),
        tag_busy & !(load_response & returned.eq(next_tag)),
    ));
    pending
}

fn load_metadata<'a>(
    domain: Domain<'a>,
    depth: usize,
    flush: Value<'a>,
    allocate: Value<'a>,
    load_tag: Value<'a>,
    payload: Value<'a>,
    (response, response_tag): (Value<'a>, Value<'a>),
) -> Value<'a> {
    let c = domain.circuit();
    let entries: Vec<_> = (0..depth)
        .map(|i| {
            let valid = domain.reg_init(&format!("metaValid_{i}"), c.uint(0, 1));
            let tag = domain.reg(&format!("metaTag_{i}"), UInt(TAG_WIDTH));
            let hit = valid & tag.eq(response_tag);
            let free = !valid | (response & hit);
            (valid, tag, hit, free)
        })
        .collect();
    let full = !entries
        .iter()
        .fold(c.uint(0, 1), |any_free, entry| any_free | entry.3);
    let mut earlier_free = c.uint(0, 1);
    let mut cases = Vec::with_capacity(depth);
    for (i, (valid, tag, hit, free)) in entries.into_iter().enumerate() {
        let selected = if i == 0 {
            free | (full & allocate)
        } else {
            free & !earlier_free
        };
        earlier_free = earlier_free | free;
        valid.connect(!flush & (!free | (allocate & selected)));
        c.when(selected, || tag.connect(load_tag));
        let meta = domain.reg_enable(&format!("metaPayload_{i}"), payload, selected);
        cases.push((hit, meta));
    }
    mux_case(c.uint(0, payload.width()), &cases)
}

#[derive(Clone, Copy)]
struct ForwardedLoad<'a> {
    valid: Value<'a>,
    tag: Value<'a>,
    data: Value<'a>,
    offset: Value<'a>,
    op: Value<'a>,
}

#[derive(Clone, Copy)]
struct Access<'a> {
    uop_bus_fire: Value<'a>,
    bus_store_fire: Value<'a>,
    bus_load_allocate: Value<'a>,
    sb_empty: Value<'a>,
    sb_push: Value<'a>,
    fwd_hit: Value<'a>,
    response: ForwardedLoad<'a>,
}

pub struct MemPath<'a>(pub CoreConfig, pub &'a [AddrRange]);

impl Generator for MemPath<'_> {
    const NAME: &'static str = "MemPath";

    fn ports(&self) -> Vec<Port<'static>> {
        MemPathIo::ports(self.0)
    }

    fn architecture(&self, c: &Circuit) {
        let cfg = self.0;
        let policy = cfg.policy;
        let width = cfg.width();
        let offset_bits = offset_width(width);
        let lanes = width / 8;
        let op_width = if width == 64 { 11 } else { 8 };
        let sb_depth = policy.store_buffer_depth;
        let lsq_depth = policy.lsq_depth;
        let lsu_format_in_lsu = policy.lsu_format_in_lsu;
        assert!(
            sb_depth == 0 || (sb_depth >= 2 && sb_depth.is_power_of_two()),
            "store buffer depth must be 0 or a power of two of at least 2"
        );
        assert!(
            sb_depth == 0 || lsq_depth > 0,
            "store buffer requires a completion queue"
        );
        assert!(
            lsq_depth == 0 || (lsq_depth >= 2 && lsq_depth.is_power_of_two()),
            "lsq depth must be zero or a power of two of at least 2"
        );

        let io = MemPathIo::bind(c);
        let domain = c.domain(io.clock, !io.reset_n);
        let zero = c.uint(0, 1);
        let one = c.uint(1, 1);

        let issue = io.path.field("issue");
        let issue_valid = issue.field("valid");
        let issue_first = issue.field("first");
        let slot = issue.field("bits");
        let src = slot.field("src");
        let base = src.index(0);
        let displacement = src.index(1);
        let addr = if policy.alu == AluStyle::Carry {
            (base + displacement).bits(width - 1, 0).node("addr")
        } else {
            prefix_add(c, "memAddr", base, displacement, zero)
                .0
                .node("addr")
        };
        let offset = addr.bits(offset_bits - 1, 0);
        let word_addr = addr
            .bits(width - 1, offset_bits)
            .cat(c.uint(0, offset_bits));
        let mmio =
            super::mmio::decode(c, base, displacement, addr, self.1, policy.alu).node("isMmio");
        let op = slot.field("op").bits(op_width - 1, 0);
        let stores = if width == 64 {
            op.bit(9).cat(op.bits(7, 5))
        } else {
            op.bits(7, 5)
        };
        let is_store = stores.or_reduce().node("isStore");
        let wstrb = write_strobe(c, stores, offset);
        let wdata = src.index(2).shl_fixed(offset.cat(c.uint(0, 3)));

        let req = Decoupled::bind(io.dbus.field("req"));
        let resp = Decoupled::bind(io.dbus.field("resp"));
        let pending_stores = domain.reg_init("pendingStores", c.uint(0, COUNT_WIDTH));
        let store_room = pending_stores.lt(c.uint(MAX_STORES, COUNT_WIDTH));
        let next_tag = domain.reg_init("nextTag", c.uint(0, LOAD_BITS));
        let tag_busy = domain.reg_init("tagBusy", zero);
        let sent = domain.reg_init("sent", zero);
        let cur_tag = domain.reg("curTag", UInt(TAG_WIDTH));

        let can_issue = io.queue.field("canAccept") & !io.queue.field("flushRisk");
        let irrevocable = io.queue.field("irrevocable");
        let flush_in = io.queue.field("flush");
        let waiting = sent & !issue_first;
        let active = issue_valid & !waiting & can_issue;

        let load_tag = next_tag.pad(TAG_WIDTH);
        let store_tag = c.uint(STORE_TAG, TAG_WIDTH);
        let tag = is_store.mux(store_tag, load_tag);
        let req_tag = waiting.mux(cur_tag, tag);
        req.bits.field("id").connect(c.uint(0, BUS_ID_WIDTH));

        let access = if sb_depth == 0 {
            let store = active & is_store & irrevocable & store_room;
            let load = active & !is_store & !tag_busy;
            let candidate = store | load;
            let permitted = irrevocable | !mmio;
            let grant = candidate & req.ready;
            req.valid.connect(candidate & permitted);
            req.bits.field("addr").connect(word_addr);
            req.bits.field("wdata").connect(wdata);
            req.bits.field("wen").connect(is_store);
            req.bits.field("wstrb").connect(wstrb);
            req.bits.field("user").connect(req_tag);
            Access {
                uop_bus_fire: grant & permitted,
                bus_store_fire: store & req.ready,
                bus_load_allocate: (load & req.ready) & permitted,
                sb_empty: one,
                sb_push: zero,
                fwd_hit: zero,
                response: ForwardedLoad {
                    valid: zero,
                    tag: c.uint(0, TAG_WIDTH),
                    data: c.uint(0, width),
                    offset: c.uint(0, offset_bits),
                    op: c.uint(0, op_width),
                },
            }
        } else {
            let sb_ptr_w = sb_depth.ilog2();
            let sb_valid = domain.reg("sbValid", Bool.vector(sb_depth));
            let sb_committed = domain.reg("sbCommitted", Bool.vector(sb_depth));
            let sb_addr = domain.reg("sbAddr", UInt(width).vector(sb_depth));
            let sb_data = domain.reg("sbData", UInt(width).vector(sb_depth));
            let sb_strb = domain.reg("sbStrb", UInt(lanes).vector(sb_depth));
            let sb_head = domain.reg_init("sbHead", c.uint(0, sb_ptr_w));
            let sb_commit = domain.reg_init("sbCommit", c.uint(0, sb_ptr_w));
            let sb_tail = domain.reg_init("sbTail", c.uint(0, sb_ptr_w));

            let sb_resp_valid = domain.reg_init("sbRespValid", zero);
            let sb_resp_tag = domain.reg("sbRespTag", UInt(TAG_WIDTH));
            let sb_resp_data = domain.reg("sbRespData", UInt(width));
            let sb_resp_offset = domain.reg("sbRespOffset", UInt(offset_bits));
            let sb_resp_op = domain.reg("sbRespOp", UInt(op_width));

            let sb_valid_i: Vec<_> = (0..sb_depth).map(|i| sb_valid.index(i)).collect();
            let sb_committed_i: Vec<_> = (0..sb_depth).map(|i| sb_committed.index(i)).collect();
            let sb_addr_i: Vec<_> = (0..sb_depth).map(|i| sb_addr.index(i)).collect();
            let sb_data_i: Vec<_> = (0..sb_depth).map(|i| sb_data.index(i)).collect();
            let sb_strb_i: Vec<_> = (0..sb_depth).map(|i| sb_strb.index(i)).collect();
            let any_valid = sb_valid_i.iter().fold(zero, |acc, &v| acc | v);
            let all_valid = sb_valid_i.iter().fold(one, |acc, &v| acc & v);
            let empty = !any_valid;
            let full = all_valid;

            let lmask = load_mask(c, op, offset);
            let age_indices: Vec<_> = (0..sb_depth)
                .map(|k| (sb_head + c.uint(u64::from(k), sb_ptr_w)).bits(sb_ptr_w - 1, 0))
                .collect();
            let overlaps: Vec<_> = age_indices
                .iter()
                .map(|&idx| {
                    let strb_and = sb_strb.at(idx) & lmask;
                    sb_valid.at(idx)
                        & sb_addr.at(idx).eq(word_addr)
                        & strb_and.neq(c.uint(0, lanes))
                })
                .collect();
            let any_overlap = overlaps.iter().fold(zero, |acc, &hit| acc | hit);
            let mut strb_cases = Vec::with_capacity(sb_depth as usize);
            let mut data_cases = Vec::with_capacity(sb_depth as usize);
            for k in (0..sb_depth).rev() {
                let idx = age_indices[k as usize];
                strb_cases.push((overlaps[k as usize], sb_strb.at(idx)));
                data_cases.push((overlaps[k as usize], sb_data.at(idx)));
            }
            let youngest_strb = mux_case(c.uint(0, lanes), &strb_cases);
            let youngest_data = mux_case(c.uint(0, width), &data_cases);
            let covered = (youngest_strb & lmask).eq(lmask);
            let can_forward = any_overlap & covered;
            let forward = active & !is_store & !mmio & !tag_busy & can_forward & !flush_in;
            let push_store = active & is_store & !mmio & !full & !flush_in;
            let take_mmio_store = active & is_store & mmio & irrevocable & empty & store_room;
            let direct_load =
                active & !is_store & !tag_busy & mmio.mux(irrevocable & empty, !any_overlap);
            let drain_valid = sb_valid.at(sb_head) & sb_committed.at(sb_head) & store_room;
            let take_load = direct_load & !full;
            let take_drain = drain_valid & !take_load & !take_mmio_store;
            let bus_write = take_drain | take_mmio_store;
            let load_fire = take_load & req.ready;
            let mmio_store_fire = take_mmio_store & req.ready;
            let drain_fire = take_drain & req.ready;

            req.valid.connect(take_load | bus_write);
            req.bits
                .field("addr")
                .connect(take_drain.mux(sb_addr.at(sb_head), word_addr));
            req.bits
                .field("wdata")
                .connect(take_drain.mux(sb_data.at(sb_head), wdata));
            req.bits.field("wen").connect(bus_write);
            req.bits
                .field("wstrb")
                .connect(take_drain.mux(sb_strb.at(sb_head), wstrb));
            req.bits
                .field("user")
                .connect(bus_write.mux(store_tag, load_tag));

            let commit_store = io.queue.field("commitStore");
            c.when(drain_fire, || {
                for i in 0..sb_depth {
                    c.when(sb_head.eq(c.uint(u64::from(i), sb_ptr_w)), || {
                        sb_valid_i[i as usize].connect(zero);
                        sb_committed_i[i as usize].connect(zero);
                    });
                }
                sb_head.connect((sb_head + c.uint(1, sb_ptr_w)).bits(sb_ptr_w - 1, 0));
            });
            c.when(commit_store, || {
                for i in 0..sb_depth {
                    c.when(sb_commit.eq(c.uint(u64::from(i), sb_ptr_w)), || {
                        sb_committed_i[i as usize].connect(one);
                    });
                }
                sb_commit.connect((sb_commit + c.uint(1, sb_ptr_w)).bits(sb_ptr_w - 1, 0));
            });
            c.when(push_store, || {
                for i in 0..sb_depth {
                    c.when(sb_tail.eq(c.uint(u64::from(i), sb_ptr_w)), || {
                        sb_valid_i[i as usize].connect(one);
                        sb_committed_i[i as usize].connect(zero);
                        sb_addr_i[i as usize].connect(word_addr);
                        sb_data_i[i as usize].connect(wdata);
                        sb_strb_i[i as usize].connect(wstrb);
                    });
                }
                sb_tail.connect((sb_tail + c.uint(1, sb_ptr_w)).bits(sb_ptr_w - 1, 0));
            });
            sb_resp_valid.connect(forward);
            c.when(forward, || {
                sb_resp_tag.connect(load_tag);
                sb_resp_data.connect(youngest_data);
                sb_resp_offset.connect(offset);
                sb_resp_op.connect(op);
            });
            c.when(flush_in, || {
                for i in 0..sb_depth {
                    c.when(!sb_committed_i[i as usize], || {
                        sb_valid_i[i as usize].connect(zero);
                    });
                }
                sb_tail.connect(sb_commit);
            });
            c.when(!io.reset_n, || {
                for i in 0..sb_depth {
                    sb_valid_i[i as usize].connect(zero);
                    sb_committed_i[i as usize].connect(zero);
                }
            });

            Access {
                uop_bus_fire: load_fire | mmio_store_fire,
                bus_store_fire: mmio_store_fire | drain_fire,
                bus_load_allocate: load_fire,
                sb_empty: empty & !sb_resp_valid,
                sb_push: push_store,
                fwd_hit: forward,
                response: ForwardedLoad {
                    valid: sb_resp_valid,
                    tag: sb_resp_tag,
                    data: sb_resp_data,
                    offset: sb_resp_offset,
                    op: sb_resp_op,
                },
            }
        };

        let uop_bus_fire = access.uop_bus_fire;
        let bus_load_allocate = access.bus_load_allocate;
        let bus_store_fire = access.bus_store_fire;
        let sb_push = access.sb_push;
        let fwd_hit = access.fwd_hit;
        let fwd = access.response;
        let fwd_valid = fwd.valid;
        let tag_advance = bus_load_allocate | fwd_hit;

        c.when(!issue_valid | issue_first, || sent.connect(zero));
        c.when(uop_bus_fire, || {
            cur_tag.connect(tag);
            sent.connect(one);
        });

        let response_tag = resp.bits.field("user");
        let bus_data = resp.bits.field("data");
        let is_ack = response_tag.bit(LOAD_BITS);
        resp.ready.connect(!fwd_valid);
        let bus_resp_fire = resp.valid & !fwd_valid;
        let load_response = bus_resp_fire & !is_ack;
        let store_ack = bus_resp_fire & is_ack;
        let returned = response_tag.bits(LOAD_BITS - 1, 0);
        let pending_loads = track_loads(
            domain,
            next_tag,
            tag_busy,
            bus_load_allocate,
            tag_advance,
            load_response,
            returned,
        );
        io.drained
            .connect(!pending_loads & !pending_stores.or_reduce() & access.sb_empty);

        let count_one = c.uint(1, COUNT_WIDTH);
        c.when(bus_store_fire & !store_ack, || {
            pending_stores.connect((pending_stores + count_one).bits(COUNT_WIDTH - 1, 0));
        })
        .elsewhen(store_ack & !bus_store_fire, || {
            pending_stores.connect((pending_stores - count_one).bits(COUNT_WIDTH - 1, 0));
        });

        io.path
            .field("slotRelease")
            .connect(uop_bus_fire | sb_push | fwd_hit);
        io.queue.field("reqTag").connect(req_tag);
        if !lsu_format_in_lsu && lsq_depth > 0 {
            io.queue.field("offset").connect(offset);
        }
        if sb_depth > 0 {
            io.queue.field("storePush").connect(sb_push);
        }
        let answer = io.queue.field("resp");
        answer.field("valid").connect(fwd_valid | load_response);
        answer
            .field("bits")
            .field("tag")
            .connect(fwd_valid.mux(fwd.tag, response_tag));
        let resp_word = fwd_valid.mux(fwd.data, bus_data);
        let answer_data = if lsu_format_in_lsu && lsq_depth > 0 {
            let meta = load_metadata(
                domain,
                lsq_depth as usize,
                flush_in,
                bus_load_allocate,
                load_tag,
                offset.cat(op),
                (load_response, response_tag),
            );
            let bus_offset = meta.bits(meta.width() - 1, op_width);
            let bus_op = meta.bits(op_width - 1, 0);
            let fmt_offset = fwd_valid.mux(fwd.offset, bus_offset);
            let fmt_op = fwd_valid.mux(fwd.op, bus_op);
            load_word(c, resp_word, fmt_offset, fmt_op)
        } else {
            resp_word
        };
        answer.field("bits").field("data").connect(answer_data);

        let zero_word = c.uint(0, width);
        let (done, result_data) = if sb_depth > 0 {
            ((uop_bus_fire & is_store) | sb_push, zero_word)
        } else if lsq_depth > 0 {
            (bus_store_fire, zero_word)
        } else {
            let hit = load_response & issue_valid & waiting & response_tag.eq(req_tag);
            let load_data = load_word(c, bus_data, offset, op);
            (
                (uop_bus_fire & is_store) | hit,
                is_store.mux(zero_word, load_data),
            )
        };
        io.path.field("done").connect(done);
        let result = io.path.field("result");
        result.field("data").connect(result_data);
        result.field("next_pc").connect(slot.field("next_pc"));
        result.field("csr_type").connect(c.uint(0, 3));
        result.field("csr_data").connect(zero_word);
        result.field("is_mmio").connect(mmio);
        result.field("is_mret").connect(zero);
    }
}
