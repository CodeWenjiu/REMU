mod bank;
mod config;
mod lookup;
mod path;
mod replace;

use bank::{BankInputs, build_bank};
use config::log2_ceil;
use nzea::{
    Circuit, Generator, Port,
    Type::{Bool, Clock, UInt},
    Value, mux_tree,
};
use path::{Queue, QueueInput, SliceIo, buffer_slice};
use rtl_common::signals;

pub use config::{AddrRange, CacheConfig, CacheParameter, Replacement, WritePolicy};

fn zero_width<'a>(c: &'a Circuit, width: u32) -> Value<'a> {
    assert!(width > 0);
    let low = width.min(64);
    let mut value = c.uint(0, low);
    let mut remaining = width - low;
    while remaining > 0 {
        let chunk = remaining.min(64);
        value = c.uint(0, chunk).cat(value);
        remaining -= chunk;
    }
    value
}

fn validate(parameter: &CacheParameter) {
    let cfg = parameter.config;
    assert!(parameter.addr_width >= 1, "addr_width must be >= 1");
    assert!(
        parameter.data_width >= 8 && parameter.data_width.is_multiple_of(8),
        "data_width must be a whole number of bytes"
    );
    assert_eq!(
        parameter.addr_width, parameter.data_width,
        "lite_bus uses one width for both address and data"
    );
    assert!(parameter.user_width >= 1, "user_width must be >= 1");
    assert!(parameter.id_width >= 1, "id_width must be >= 1");
    assert!(parameter.outstanding >= 1, "outstanding must be >= 1");
    assert!(
        cfg.sets >= 2 && cfg.sets.is_power_of_two(),
        "sets must be a power of two >= 2"
    );
    assert!(
        cfg.ways >= 2 && cfg.ways.is_power_of_two(),
        "ways must be a power of two >= 2"
    );
    assert!(
        cfg.line_bytes >= 4 && cfg.line_bytes.is_power_of_two(),
        "line_bytes must be a power of two >= 4"
    );
    let word_bytes = parameter.data_width / 8;
    assert!(
        word_bytes.is_power_of_two(),
        "data_width/8 must be a power of two"
    );
    assert!(
        cfg.line_bytes.is_multiple_of(word_bytes),
        "line_bytes must be a whole number of data words"
    );
    let beats = cfg.line_bytes / word_bytes;
    assert!(
        beats >= 1 && beats.is_power_of_two(),
        "line beat count must be a power of two"
    );
    assert!(
        parameter.addr_width > cfg.index_bits() + cfg.offset_bits(),
        "address has no room for a tag"
    );
    assert!(
        !parameter.cacheable.is_empty(),
        "a cache needs at least one cacheable window"
    );
    for range in &parameter.cacheable {
        let _ = range.end_exclusive();
    }
}

struct ICacheIo<'a> {
    clock: Value<'a>,
    reset_n: Value<'a>,
    top: Value<'a>,
    bottom: Value<'a>,
}

impl<'a> ICacheIo<'a> {
    fn ports(parameter: &CacheParameter) -> Vec<Port<'static>> {
        vec![
            Port::Input("clock", Clock),
            Port::Input("resetN", Bool),
            Port::Input(
                "top",
                signals::lite_bus(
                    parameter.addr_width,
                    parameter.user_width,
                    parameter.id_width,
                    false,
                ),
            ),
            Port::Output(
                "bottom",
                signals::lite_bus(
                    parameter.addr_width,
                    parameter.user_width,
                    parameter.id_width,
                    true,
                ),
            ),
        ]
    }

    fn bind(c: &'a Circuit) -> Self {
        Self {
            clock: c.signal("clock"),
            reset_n: c.signal("resetN"),
            top: c.signal("top"),
            bottom: c.signal("bottom"),
        }
    }
}

struct DCacheIo<'a> {
    clock: Value<'a>,
    reset_n: Value<'a>,
    top: Value<'a>,
    bottom: Value<'a>,
}

impl<'a> DCacheIo<'a> {
    fn ports(parameter: &CacheParameter) -> Vec<Port<'static>> {
        vec![
            Port::Input("clock", Clock),
            Port::Input("resetN", Bool),
            Port::Input(
                "top",
                signals::lite_bus(
                    parameter.addr_width,
                    parameter.user_width,
                    parameter.id_width,
                    true,
                ),
            ),
            Port::Output(
                "bottom",
                signals::lite_bus(
                    parameter.addr_width,
                    parameter.user_width,
                    parameter.id_width,
                    true,
                ),
            ),
        ]
    }

    fn bind(c: &'a Circuit) -> Self {
        Self {
            clock: c.signal("clock"),
            reset_n: c.signal("resetN"),
            top: c.signal("top"),
            bottom: c.signal("bottom"),
        }
    }
}

pub struct ICache(pub CacheParameter);

impl Generator for ICache {
    const NAME: &'static str = "ICache";

    fn ports(&self) -> Vec<Port<'static>> {
        ICacheIo::ports(&self.0)
    }

    fn architecture(&self, c: &Circuit) {
        let parameter = &self.0;
        validate(parameter);
        let cfg = &parameter.config;
        let io = ICacheIo::bind(c);
        let reset = !io.reset_n;
        let domain = c.domain(io.clock, reset);

        let top_req = io.top.field("req");
        let top_resp = io.top.field("resp");
        let top_req_valid = top_req.field("valid");
        let top_req_ready = top_req.field("ready");
        let top_req_bits = top_req.field("bits");
        let top_resp_valid = top_resp.field("valid");
        let top_resp_ready = top_resp.field("ready");
        let top_resp_bits = top_resp.field("bits");

        let queue = Queue::new(
            c,
            domain,
            "queue",
            cfg,
            parameter.addr_width,
            top_req_bits.ty(),
        );
        let stage = lookup::stage(
            c,
            parameter,
            queue.stage_req.field("addr"),
            &queue.stage_rows,
            &queue.stage_vd,
        );
        let settling = queue.stage_settling();

        let bank_ack = c.wire("bankAck", Bool);
        let bank_req_ready = c.wire("bankBottomReqReady", Bool);
        let bottom_resp = io.bottom.field("resp");
        let bottom_resp_valid = bottom_resp.field("valid");
        let bottom_resp_ready = bottom_resp.field("ready");
        let bottom_resp_bits = bottom_resp.field("bits");

        let one = c.uint(1, 1);
        let zero = c.uint(0, 1);
        let bank = build_bank(
            c,
            domain,
            reset,
            parameter,
            BankInputs {
                rd_addr: queue.head_req.field("addr"),
                rd_en: queue.head_valid,
                stage_addr: queue.stage_req.field("addr"),
                vd: queue.stage_vd.clone(),
                miss: settling & stage.miss,
                miss_cacheable: stage.cacheable_hit,
                hit: settling & stage.hit,
                hit_way: stage.way,
                wr_valid: zero,
                wr_dirty: zero,
                wr_set: c.uint(0, cfg.index_bits()),
                wr_way: c.uint(0, cfg.way_bits()),
                wr_data: zero_width(c, cfg.row_width(parameter.addr_width)),
                ack: bank_ack,
                engine_free: one,
                bottom_req_ready: bank_req_ready,
                bottom_resp_valid,
                bottom_resp_data: bottom_resp_bits.field("data"),
            },
        );

        let resp_valid = queue.stage_valid & (!stage.miss | bank.fill_ready);
        top_resp_valid.connect(resp_valid);
        top_resp_bits
            .field("data")
            .connect(stage.miss.mux(bank.fill_data, stage.word));
        top_resp_bits
            .field("user")
            .connect(queue.stage_req.field("user"));
        top_resp_bits
            .field("id")
            .connect(queue.stage_req.field("id"));
        let resp_fire = resp_valid & top_resp_ready;
        bank_ack.connect(stage.miss & resp_fire);

        let promote = queue.head_valid & (!queue.stage_valid | resp_fire);
        top_req_ready.connect(queue.accept(promote));
        queue.advance(
            c,
            promote,
            resp_fire,
            QueueInput {
                valid: top_req_valid,
                req: top_req_bits,
            },
            &bank.rd_rows,
            &bank.vd_bits,
        );

        let bottom_req = io.bottom.field("req");
        let bottom_req_valid = bottom_req.field("valid");
        let bottom_req_ready = bottom_req.field("ready");
        let bottom_req_bits = bottom_req.field("bits");
        let bank_bottom_bits = c.wire("bankBottomBits", bottom_req_bits.ty());
        bank_bottom_bits.field("addr").connect(bank.bottom_req_addr);
        bank_bottom_bits
            .field("wdata")
            .connect(bank.bottom_req_wdata);
        bank_bottom_bits.field("wen").connect(bank.bottom_req_wen);
        bank_bottom_bits
            .field("wstrb")
            .connect(bank.bottom_req_wstrb);
        bank_bottom_bits.field("user").connect(bank.bottom_req_user);
        bank_bottom_bits.field("id").connect(bank.bottom_req_id);
        let slice_ready = buffer_slice(
            c,
            domain,
            "bottomSlice",
            SliceIo {
                in_valid: bank.bottom_req_valid,
                in_bits: bank_bottom_bits,
                out_valid: bottom_req_valid,
                out_ready: bottom_req_ready,
                out_bits: bottom_req_bits,
            },
        );
        bank_req_ready.connect(slice_ready);
        bottom_resp_ready.connect(bank.bottom_resp_ready);
    }
}

pub struct DCache(pub CacheParameter);

impl Generator for DCache {
    const NAME: &'static str = "DCache";

    fn ports(&self) -> Vec<Port<'static>> {
        DCacheIo::ports(&self.0)
    }

    fn architecture(&self, c: &Circuit) {
        let parameter = &self.0;
        validate(parameter);
        let cfg = &parameter.config;
        let io = DCacheIo::bind(c);
        let reset = !io.reset_n;
        let domain = c.domain(io.clock, reset);

        let aw = parameter.addr_width;
        let dw = parameter.data_width;
        let ways = cfg.ways;
        let index_bits = cfg.index_bits();
        let line_beats = cfg.line_beats(dw);
        let line_bits = cfg.line_bits();
        let row_width = cfg.row_width(aw);
        let byte_bits = log2_ceil(dw / 8);
        let word_off_bits = cfg.word_off_bits(dw);
        let word_width = word_off_bits.max(1);
        let strb_bits = dw / 8;
        let is_write_back = cfg.write_policy == WritePolicy::WriteBack;
        let zero = c.uint(0, 1);
        let one = c.uint(1, 1);
        let is_wb = if is_write_back { one } else { zero };

        let top_req = io.top.field("req");
        let top_resp = io.top.field("resp");
        let top_req_valid = top_req.field("valid");
        let top_req_ready = top_req.field("ready");
        let top_req_bits = top_req.field("bits");
        let top_resp_valid = top_resp.field("valid");
        let top_resp_ready = top_resp.field("ready");
        let top_resp_bits = top_resp.field("bits");

        let bottom_req = io.bottom.field("req");
        let bottom_req_valid = bottom_req.field("valid");
        let bottom_req_ready = bottom_req.field("ready");
        let bottom_req_bits = bottom_req.field("bits");
        let bottom_resp = io.bottom.field("resp");
        let bottom_resp_valid = bottom_resp.field("valid");
        let bottom_resp_ready = bottom_resp.field("ready");
        let bottom_resp_bits = bottom_resp.field("bits");

        let queue = Queue::new(c, domain, "queue", cfg, aw, top_req_bits.ty());
        let stage = lookup::stage(
            c,
            parameter,
            queue.stage_req.field("addr"),
            &queue.stage_rows,
            &queue.stage_vd,
        );
        let settling = queue.stage_settling();
        let t1_store = queue.stage_req.field("wen");
        let wb_store_hit = is_wb & t1_store & stage.hit & stage.cacheable_hit;

        let ack_bits = 6u32;
        let evict_ack_bits = log2_ceil(line_beats + 1);
        let t1_store_sent = domain.reg_init("t1StoreSent", zero);
        let store_write_pending = domain.reg_init("storeWritePending", zero);
        let store_write_landed = domain.reg_init("storeWriteLanded", zero);
        let store_acks = domain.reg_init("storeAcks", c.uint(0, ack_bits));
        let stage_dt: Vec<_> = (0..ways)
            .map(|w| domain.reg(&format!("stageDt{w}"), Bool))
            .collect();
        let evict_active = domain.reg_init("evictActive", zero);
        let evict_row = domain.reg("evictRow", UInt(row_width));
        let evict_set = domain.reg("evictSet", UInt(index_bits));
        let evict_beat = domain.reg_init("evictBeat", c.uint(0, word_width));
        let evict_acks = domain.reg_init("evictAcks", c.uint(0, evict_ack_bits));
        let evict_acks_pending = if is_write_back {
            evict_acks.neq(c.uint(0, evict_ack_bits))
        } else {
            zero
        };
        let wb_ack_valid = domain.reg_init("wbAckValid", zero);
        let wb_ack_user = domain.reg("wbAckUser", UInt(parameter.user_width));
        let wb_ack_id = domain.reg("wbAckId", UInt(parameter.id_width));
        let load_held = domain.reg_init("loadHeld", zero);

        let stores_pending = store_acks.neq(c.uint(0, ack_bits));
        let store_room = store_acks.lt(c.uint(32, ack_bits));
        let store_update = settling & t1_store & stage.hit;
        let store_done =
            queue.stage_valid & t1_store & t1_store_sent & (store_write_landed | !stage.hit);

        let way_row = mux_tree(stage.way, &queue.stage_rows);
        let old_line = way_row.bits(line_bits - 1, 0);
        let old_beats: Vec<_> = (0..line_beats)
            .map(|i| old_line.bits((i + 1) * dw - 1, i * dw))
            .collect();
        let old_word = mux_tree(stage.view.word, &old_beats);
        let wdata = queue.stage_req.field("wdata");
        let wstrb = queue.stage_req.field("wstrb");
        let merged_bytes: Vec<_> = (0..strb_bits)
            .map(|b| {
                wstrb.bit(b).mux(
                    wdata.bits(b * 8 + 7, b * 8),
                    old_word.bits(b * 8 + 7, b * 8),
                )
            })
            .collect();
        let merged_word = merged_bytes[1..]
            .iter()
            .fold(merged_bytes[0], |low, &high| high.cat(low));
        let store_beats: Vec<_> = (0..line_beats)
            .map(|i| {
                stage
                    .view
                    .word
                    .eq(c.uint(i as u64, word_width))
                    .mux(merged_word, old_beats[i as usize])
            })
            .collect();
        let new_line = store_beats[1..]
            .iter()
            .fold(store_beats[0], |low, &high| high.cat(low));
        let store_row_bits = stage.tag.cat(new_line);

        let bank_ack = c.wire("bankAck", Bool);
        let bank_req_ready = c.wire("bankBottomReqReady", Bool);
        let bank_resp_valid = c.wire("bankRespValid", Bool);
        let engine_free = !stores_pending & !(is_wb & (evict_active | evict_acks_pending));
        let bank = build_bank(
            c,
            domain,
            reset,
            parameter,
            BankInputs {
                rd_addr: queue.head_req.field("addr"),
                rd_en: queue.head_valid,
                stage_addr: queue.stage_req.field("addr"),
                vd: queue.stage_vd.clone(),
                miss: settling & stage.miss & !t1_store,
                miss_cacheable: stage.cacheable_hit,
                hit: settling & stage.hit,
                hit_way: stage.way,
                wr_valid: store_update,
                wr_dirty: is_wb,
                wr_set: stage.view.set,
                wr_way: stage.way,
                wr_data: store_row_bits,
                ack: bank_ack,
                engine_free,
                bottom_req_ready: bank_req_ready,
                bottom_resp_valid: bank_resp_valid,
                bottom_resp_data: bottom_resp_bits.field("data"),
            },
        );

        let engine_running = bank.bottom_resp_ready;
        let evict_ack_eligible = is_wb & !engine_running & !stores_pending & evict_acks_pending;
        let evict_ack_fire = evict_ack_eligible & bottom_resp_valid;
        let ack_eligible = !engine_running & stores_pending & !load_held;
        let ack_valid = ack_eligible & bottom_resp_valid;
        let wb_ack_offer = is_wb & wb_ack_valid & !ack_valid & !load_held & !stores_pending;
        let load_valid = queue.stage_valid
            & !t1_store
            & (!stage.miss | bank.fill_ready)
            & !stores_pending
            & !wb_ack_valid;
        let load_data = stage.miss.mux(bank.fill_data, stage.word);
        let load_offered = load_valid & !ack_valid & !wb_ack_offer;
        load_held.connect(load_offered & !top_resp_ready);
        top_resp_valid.connect(ack_valid | wb_ack_offer | load_valid);
        top_resp_bits.field("data").connect(ack_valid.mux(
            bottom_resp_bits.field("data"),
            wb_ack_offer.mux(c.uint(0, dw), load_data),
        ));
        top_resp_bits.field("user").connect(ack_valid.mux(
            bottom_resp_bits.field("user"),
            wb_ack_offer.mux(wb_ack_user, queue.stage_req.field("user")),
        ));
        top_resp_bits.field("id").connect(ack_valid.mux(
            bottom_resp_bits.field("id"),
            wb_ack_offer.mux(wb_ack_id, queue.stage_req.field("id")),
        ));
        let load_fire = load_offered & top_resp_ready;
        let ack_fire = ack_valid & top_resp_ready;
        let wb_ack_fire = wb_ack_offer & top_resp_ready;
        let near_resp_ready = engine_running | evict_ack_eligible | (ack_eligible & top_resp_ready);
        bank_resp_valid.connect(bottom_resp_valid & engine_running);
        bottom_resp_ready.connect(near_resp_ready);
        bank_ack.connect(stage.miss & load_fire);

        let slot_done = load_fire | store_done;
        let evict_busy = is_wb & (evict_active | evict_acks_pending);
        let promote = queue.head_valid
            & (!queue.stage_valid | slot_done)
            & queue
                .head_req
                .field("wen")
                .mux(!bank.busy & !evict_busy, one);
        top_req_ready.connect(queue.accept(promote));
        queue.advance(
            c,
            promote,
            slot_done,
            QueueInput {
                valid: top_req_valid,
                req: top_req_bits,
            },
            &bank.rd_rows,
            &bank.vd_bits,
        );
        c.when(promote, || {
            for w in 0..ways {
                stage_dt[w as usize].connect(bank.dt_bits[w as usize]);
            }
        });

        let evict_line_tag = evict_row.bits(row_width - 1, line_bits);
        let mut evict_prefix = evict_line_tag.cat(evict_set);
        if word_off_bits > 0 {
            evict_prefix = evict_prefix.cat(evict_beat);
        }
        let evict_addr = if byte_bits > 0 {
            evict_prefix.cat(c.uint(0, byte_bits))
        } else {
            evict_prefix
        };
        let evict_words: Vec<_> = (0..line_beats)
            .map(|i| evict_row.bits((i + 1) * dw - 1, i * dw))
            .collect();
        let evict_word = if line_beats == 1 {
            evict_words[0]
        } else {
            mux_tree(evict_beat, &evict_words)
        };
        let evict_req = is_wb & evict_active & !bank.busy & !stores_pending;
        let store_req = queue.stage_valid
            & t1_store
            & !wb_store_hit
            & !t1_store_sent
            & !bank.busy
            & !evict_busy
            & store_room;
        let near_req_valid = bank.bottom_req_valid | evict_req | store_req;
        let all_ones_strb = !c.uint(0, strb_bits);
        let near_addr = bank.busy.mux(
            bank.bottom_req_addr,
            evict_req.mux(evict_addr, queue.stage_req.field("addr")),
        );
        let near_wdata = bank.busy.mux(
            bank.bottom_req_wdata,
            evict_req.mux(evict_word, queue.stage_req.field("wdata")),
        );
        let near_wen = bank.busy.mux(bank.bottom_req_wen, one);
        let near_wstrb = bank.busy.mux(
            bank.bottom_req_wstrb,
            evict_req.mux(all_ones_strb, queue.stage_req.field("wstrb")),
        );
        let near_user = bank.busy.mux(
            bank.bottom_req_user,
            evict_req.mux(
                c.uint(0, parameter.user_width),
                queue.stage_req.field("user"),
            ),
        );
        let near_id = bank.busy.mux(
            bank.bottom_req_id,
            evict_req.mux(c.uint(0, parameter.id_width), queue.stage_req.field("id")),
        );
        let near_bits = c.wire("nearReqBits", bottom_req_bits.ty());
        near_bits.field("addr").connect(near_addr);
        near_bits.field("wdata").connect(near_wdata);
        near_bits.field("wen").connect(near_wen);
        near_bits.field("wstrb").connect(near_wstrb);
        near_bits.field("user").connect(near_user);
        near_bits.field("id").connect(near_id);
        let near_ready = buffer_slice(
            c,
            domain,
            "bottomSlice",
            SliceIo {
                in_valid: near_req_valid,
                in_bits: near_bits,
                out_valid: bottom_req_valid,
                out_ready: bottom_req_ready,
                out_bits: bottom_req_bits,
            },
        );
        bank_req_ready.connect(near_ready);
        let evict_fire = evict_req & near_ready;
        let store_fire = store_req & near_ready;

        let store_inc = store_fire.mux(c.uint(1, ack_bits), c.uint(0, ack_bits));
        let store_dec = ack_fire.mux(c.uint(1, ack_bits), c.uint(0, ack_bits));
        store_acks.connect((store_acks + store_inc - store_dec).bits(ack_bits - 1, 0));

        if is_write_back {
            let victim_way = bank.victim_way;
            let victim_planned =
                mux_tree(victim_way, &queue.stage_vd) & mux_tree(victim_way, &stage_dt);
            let start_evict = settling
                & stage.miss
                & !t1_store
                & stage.cacheable_hit
                & !bank.fill_match
                & victim_planned;
            c.when(start_evict, || {
                evict_active.connect(one);
                evict_row.connect(mux_tree(victim_way, &queue.stage_rows));
                evict_set.connect(stage.view.set);
                evict_beat.connect(c.uint(0, word_width));
            });
            if line_beats == 1 {
                c.when(evict_fire, || evict_active.connect(zero));
            } else {
                c.when(evict_fire, || {
                    c.when(
                        evict_beat.eq(c.uint((line_beats - 1) as u64, word_off_bits)),
                        || evict_active.connect(zero),
                    )
                    .otherwise(|| {
                        evict_beat.connect(
                            (evict_beat + c.uint(1, word_off_bits)).bits(word_off_bits - 1, 0),
                        );
                    });
                });
            }
            let evict_inc = evict_fire.mux(c.uint(1, evict_ack_bits), c.uint(0, evict_ack_bits));
            let evict_dec =
                evict_ack_fire.mux(c.uint(1, evict_ack_bits), c.uint(0, evict_ack_bits));
            evict_acks.connect((evict_acks + evict_inc - evict_dec).bits(evict_ack_bits - 1, 0));
            c.when(settling & wb_store_hit, || {
                wb_ack_valid.connect(one);
                wb_ack_user.connect(queue.stage_req.field("user"));
                wb_ack_id.connect(queue.stage_req.field("id"));
            });
            c.when(wb_ack_fire, || {
                wb_ack_valid.connect(zero);
                t1_store_sent.connect(one);
            });
        }

        c.when(store_update, || store_write_pending.connect(one));
        c.when(store_write_pending, || store_write_landed.connect(one));
        c.when(store_fire, || t1_store_sent.connect(one));
        let t1_retire = promote | slot_done;
        c.when(t1_retire, || {
            t1_store_sent.connect(zero);
            store_write_pending.connect(zero);
            store_write_landed.connect(zero);
        });
    }
}
