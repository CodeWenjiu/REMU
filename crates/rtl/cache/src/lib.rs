mod backend;
mod config;
mod link;
mod lookup;
mod path;
mod replace;

use backend::{CacheBackendInputs, build_cache_backend};
use config::log2_ceil;
use lookup::concat_low_first;
use nzea::{
    Circuit, Generator,
    Type::{Bool, Clock, UInt},
    Value, interface, mux_tree, when,
};
use nzea_macro::require;
use path::{Queue, QueueInput, SliceIo, buffer_slice};
use rtl_common::fabric::{LiteBus, LiteBusShape, LiteRequest};

pub use config::{AddrRange, CacheAccess, CacheConfig, CacheParameter, Replacement, WritePolicy};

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

interface! {
    pub struct CacheIo(p: &CacheParameter) {
        #[clock]
        clock: Input(Clock),
        #[reset(active_low)]
        reset_n: Input(Bool),
        top: Input(LiteBus(LiteBusShape::with_data(
            p.addr_width,
            p.data_width,
            p.user_width,
            p.id_width,
            p.config.access.is_writable(),
        ))),
        bottom: Output(LiteBus(LiteBusShape::with_data(
            p.addr_width, p.data_width, p.user_width, p.id_width, true,
        ))),
    }
}

pub struct ICache(pub CacheParameter);

impl ICache {
    pub fn validate(&self) -> Result<(), String> {
        self.0.validate()?;
        require!(
            self.0.config.access == CacheAccess::ReadOnly,
            "ICache requires read-only access"
        );
        Ok(())
    }
}

impl Generator for ICache {
    const NAME: &'static str = "ICache";
    type Io<'a> = CacheIo<'a>;

    fn parameters(&self) -> &CacheParameter {
        &self.0
    }

    fn validate_parameters(&self) {
        self.validate().expect("invalid ICache parameters");
    }

    #[nzea::named]
    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let parameter = &self.0;
        let cfg = &parameter.config;
        let domain = c.current_domain();

        let top = io.top;
        let bottom = io.bottom;
        let top_req = top.req;
        let top_resp = top.resp;
        let top_req_valid = top_req.valid;
        let top_req_ready = top_req.ready;
        let top_req_bits = top_req.bits;
        let top_resp_valid = top_resp.valid;
        let top_resp_ready = top_resp.ready;
        let top_resp_bits = top_resp.bits;

        let queue = Queue::new(domain, cfg, parameter.addr_width, top_req_bits.value().ty());
        let stage = lookup::stage(
            parameter,
            queue.stage_req.addr,
            &queue.stage_rows,
            &queue.stage_vd,
        );
        let settling = queue.stage_settling();

        let backend_ack = c.wire(Bool);
        let backend_req_ready = c.wire(Bool);
        let bottom_resp = bottom.resp;
        let bottom_resp_valid = bottom_resp.valid;
        let bottom_resp_ready = bottom_resp.ready;
        let bottom_resp_bits = bottom_resp.bits;

        let one = c.uint(1, 1);
        let zero = c.uint(0, 1);
        let backend = build_cache_backend(
            domain,
            parameter,
            CacheBackendInputs {
                rd_addr: queue.head_req.addr,
                rd_en: queue.head_valid,
                stage_addr: queue.stage_req.addr,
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
                ack: backend_ack,
                engine_free: one,
                bottom_req_ready: backend_req_ready,
                bottom_resp_valid,
                bottom_resp_data: bottom_resp_bits.data,
            },
        );

        let resp_valid = queue.stage_valid & (!stage.miss | backend.fill_ready);
        top_resp_valid.connect(resp_valid);
        top_resp_bits
            .data
            .connect(stage.miss.mux(backend.fill_data, stage.word));
        top_resp_bits.user.connect(queue.stage_req.user);
        top_resp_bits.id.connect(queue.stage_req.id);
        let resp_fire = resp_valid & top_resp_ready;
        backend_ack.connect(stage.miss & resp_fire);

        let promote = queue.head_valid & (!queue.stage_valid | resp_fire);
        top_req_ready.connect(queue.accept(promote));
        queue.advance(
            promote,
            resp_fire,
            QueueInput {
                valid: top_req_valid,
                req: top_req_bits,
            },
            &backend.rd_rows,
            &backend.vd_bits,
        );

        let bottom_req = bottom.req;
        let bottom_req_valid = bottom_req.valid;
        let bottom_req_ready = bottom_req.ready;
        let bottom_req_bits = bottom_req.bits;
        let backend_bottom_bits = LiteRequest::view(c.wire(bottom_req_bits.value().ty()));
        backend_bottom_bits.addr.connect(backend.bottom_req_addr);
        backend_bottom_bits
            .wdata()
            .connect(backend.bottom_req_wdata);
        backend_bottom_bits.wen().connect(backend.bottom_req_wen);
        backend_bottom_bits
            .wstrb()
            .connect(backend.bottom_req_wstrb);
        backend_bottom_bits.user.connect(backend.bottom_req_user);
        backend_bottom_bits.id.connect(backend.bottom_req_id);
        let slice_ready = buffer_slice(
            domain,
            SliceIo {
                in_valid: backend.bottom_req_valid,
                in_bits: backend_bottom_bits.value(),
                out_valid: bottom_req_valid,
                out_ready: bottom_req_ready,
                out_bits: bottom_req_bits.value(),
            },
        );
        backend_req_ready.connect(slice_ready);
        bottom_resp_ready.connect(backend.bottom_resp_ready);
    }
}

pub struct DCache(pub CacheParameter);

impl DCache {
    pub fn validate(&self) -> Result<(), String> {
        self.0.validate()?;
        require!(
            self.0.config.access.is_writable(),
            "DCache requires read-write access"
        );
        Ok(())
    }
}

impl Generator for DCache {
    const NAME: &'static str = "DCache";
    type Io<'a> = CacheIo<'a>;

    fn parameters(&self) -> &CacheParameter {
        &self.0
    }

    fn validate_parameters(&self) {
        self.validate().expect("invalid DCache parameters");
    }

    #[nzea::named]
    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let parameter = &self.0;
        let cfg = &parameter.config;
        let domain = c.current_domain();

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
        let is_write_back = cfg.access == CacheAccess::ReadWrite(WritePolicy::WriteBack);
        let zero = c.uint(0, 1);
        let one = c.uint(1, 1);
        let is_wb = if is_write_back { one } else { zero };

        let top = io.top;
        let bottom = io.bottom;
        let top_req = top.req;
        let top_resp = top.resp;
        let top_req_valid = top_req.valid;
        let top_req_ready = top_req.ready;
        let top_req_bits = top_req.bits;
        let top_resp_valid = top_resp.valid;
        let top_resp_ready = top_resp.ready;
        let top_resp_bits = top_resp.bits;

        let bottom_req = bottom.req;
        let bottom_req_valid = bottom_req.valid;
        let bottom_req_ready = bottom_req.ready;
        let bottom_req_bits = bottom_req.bits;
        let bottom_resp = bottom.resp;
        let bottom_resp_valid = bottom_resp.valid;
        let bottom_resp_ready = bottom_resp.ready;
        let bottom_resp_bits = bottom_resp.bits;

        let queue = Queue::new(domain, cfg, aw, top_req_bits.value().ty());
        let stage = lookup::stage(
            parameter,
            queue.stage_req.addr,
            &queue.stage_rows,
            &queue.stage_vd,
        );
        let settling = queue.stage_settling();
        let t1_store = queue.stage_req.wen();
        let wb_store_hit = is_wb & t1_store & stage.hit & stage.cacheable_hit;

        let ack_bits = 6u32;
        let evict_ack_bits = log2_ceil(line_beats + 1);
        let t1_store_sent = domain.reg_init_named("t1StoreSent", zero);
        let store_write_pending = domain.reg_init(zero);
        let store_write_landed = domain.reg_init_named("storeWriteLanded", zero);
        let store_acks = domain.reg_init_named("storeAcks", c.uint(0, ack_bits));
        let stage_dt: Vec<_> = (0..ways).map(|_| domain.reg(Bool)).collect();
        let evict_active = domain.reg_init(zero);
        let evict_row = domain.reg(UInt(row_width));
        let evict_set = domain.reg(UInt(index_bits));
        let evict_beat = domain.reg_init(c.uint(0, word_width));
        let evict_acks = domain.reg_init(c.uint(0, evict_ack_bits));
        let evict_acks_pending = if is_write_back {
            evict_acks.neq_uint(0)
        } else {
            zero
        };
        let wb_ack_valid = domain.reg_init(zero);
        let wb_ack_user = domain.reg(UInt(parameter.user_width));
        let wb_ack_id = domain.reg(UInt(parameter.id_width));
        let load_held = domain.reg_init(zero);

        let stores_pending = store_acks.neq_uint(0);
        let store_room = store_acks.lt_uint(32);
        let store_update = settling & t1_store & stage.hit;
        let store_done =
            queue.stage_valid & t1_store & t1_store_sent & (store_write_landed | !stage.hit);

        let way_row = mux_tree(stage.way, &queue.stage_rows);
        let old_line = way_row.bits(line_bits - 1, 0);
        let old_beats: Vec<_> = (0..line_beats)
            .map(|i| old_line.bits((i + 1) * dw - 1, i * dw))
            .collect();
        let old_word = mux_tree(stage.view.word, &old_beats);
        let wdata = queue.stage_req.wdata();
        let wstrb = queue.stage_req.wstrb();
        let merged_bytes = (0..strb_bits).map(|b| {
            wstrb.bit(b).mux(
                wdata.bits(b * 8 + 7, b * 8),
                old_word.bits(b * 8 + 7, b * 8),
            )
        });
        let merged_word = concat_low_first(merged_bytes);
        let store_beats = old_beats
            .into_iter()
            .enumerate()
            .map(|(i, old)| stage.view.word.eq_uint(i as u64).mux(merged_word, old));
        let new_line = concat_low_first(store_beats);
        let store_row_bits = stage.tag.cat(new_line);

        let backend_ack = c.wire(Bool);
        let backend_req_ready = c.wire(Bool);
        let backend_resp_valid = c.wire(Bool);
        let engine_free = !stores_pending & !(is_wb & (evict_active | evict_acks_pending));
        let backend = build_cache_backend(
            domain,
            parameter,
            CacheBackendInputs {
                rd_addr: queue.head_req.addr,
                rd_en: queue.head_valid,
                stage_addr: queue.stage_req.addr,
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
                ack: backend_ack,
                engine_free,
                bottom_req_ready: backend_req_ready,
                bottom_resp_valid: backend_resp_valid,
                bottom_resp_data: bottom_resp_bits.data,
            },
        );

        let engine_running = backend.bottom_resp_ready;
        let evict_ack_eligible = is_wb & !engine_running & !stores_pending & evict_acks_pending;
        let evict_ack_fire = evict_ack_eligible & bottom_resp_valid;
        let ack_eligible = !engine_running & stores_pending & !load_held;
        let ack_valid = ack_eligible & bottom_resp_valid;
        let wb_ack_offer = is_wb & wb_ack_valid & !ack_valid & !load_held & !stores_pending;
        let load_valid = queue.stage_valid
            & !t1_store
            & (!stage.miss | backend.fill_ready)
            & !stores_pending
            & !wb_ack_valid;
        let load_valid = if rtl_common::stat::active() {
            load_valid.dont_touch("loadValid")
        } else {
            load_valid
        };
        let load_data = stage.miss.mux(backend.fill_data, stage.word);
        let load_offered = load_valid & !ack_valid & !wb_ack_offer;
        load_held.connect(load_offered & !top_resp_ready);
        top_resp_valid.connect(ack_valid | wb_ack_offer | load_valid);
        top_resp_bits.data.connect(ack_valid.mux(
            bottom_resp_bits.data,
            wb_ack_offer.mux(load_data.zero(), load_data),
        ));
        top_resp_bits.user.connect(ack_valid.mux(
            bottom_resp_bits.user,
            wb_ack_offer.mux(wb_ack_user, queue.stage_req.user),
        ));
        top_resp_bits.id.connect(ack_valid.mux(
            bottom_resp_bits.id,
            wb_ack_offer.mux(wb_ack_id, queue.stage_req.id),
        ));
        let load_fire = load_offered & top_resp_ready;
        let ack_fire = ack_valid & top_resp_ready;
        let wb_ack_fire = wb_ack_offer & top_resp_ready;
        let near_resp_ready = engine_running | evict_ack_eligible | (ack_eligible & top_resp_ready);
        backend_resp_valid.connect(bottom_resp_valid & engine_running);
        bottom_resp_ready.connect(near_resp_ready);
        backend_ack.connect(stage.miss & load_fire);

        let slot_done = load_fire | store_done;
        let evict_busy = is_wb & (evict_active | evict_acks_pending);
        let promote = queue.head_valid
            & (!queue.stage_valid | slot_done)
            & queue.head_req.wen().mux(!backend.busy & !evict_busy, one);
        top_req_ready.connect(queue.accept(promote));
        queue.advance(
            promote,
            slot_done,
            QueueInput {
                valid: top_req_valid,
                req: top_req_bits,
            },
            &backend.rd_rows,
            &backend.vd_bits,
        );
        when!(promote => {
            for w in 0..ways {
                stage_dt[w as usize].connect(backend.dt_bits[w as usize]);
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
        let evict_req = is_wb & evict_active & !backend.busy & !stores_pending;
        let store_req = queue.stage_valid
            & t1_store
            & !wb_store_hit
            & !t1_store_sent
            & !backend.busy
            & !evict_busy
            & store_room;
        let near_req_valid = backend.bottom_req_valid | evict_req | store_req;
        let all_ones_strb = !c.uint(0, strb_bits);
        let near_addr = backend.busy.mux(
            backend.bottom_req_addr,
            evict_req.mux(evict_addr, queue.stage_req.addr),
        );
        let near_wdata = backend.busy.mux(
            backend.bottom_req_wdata,
            evict_req.mux(evict_word, queue.stage_req.wdata()),
        );
        let near_wen = backend.busy.mux(backend.bottom_req_wen, one);
        let near_wstrb = backend.busy.mux(
            backend.bottom_req_wstrb,
            evict_req.mux(all_ones_strb, queue.stage_req.wstrb()),
        );
        let near_user = backend.busy.mux(
            backend.bottom_req_user,
            evict_req.mux(c.uint(0, parameter.user_width), queue.stage_req.user),
        );
        let near_id = backend.busy.mux(
            backend.bottom_req_id,
            evict_req.mux(c.uint(0, parameter.id_width), queue.stage_req.id),
        );
        let near_bits = LiteRequest::view(c.wire(bottom_req_bits.value().ty()));
        near_bits.addr.connect(near_addr);
        near_bits.wdata().connect(near_wdata);
        near_bits.wen().connect(near_wen);
        near_bits.wstrb().connect(near_wstrb);
        near_bits.user.connect(near_user);
        near_bits.id.connect(near_id);
        let near_ready = buffer_slice(
            domain,
            SliceIo {
                in_valid: near_req_valid,
                in_bits: near_bits.value(),
                out_valid: bottom_req_valid,
                out_ready: bottom_req_ready,
                out_bits: bottom_req_bits.value(),
            },
        );
        backend_req_ready.connect(near_ready);
        let evict_fire = evict_req & near_ready;
        let store_fire = store_req & near_ready;

        let store_inc = store_fire.mux(store_acks.one(), store_acks.zero());
        let store_dec = ack_fire.mux(store_acks.one(), store_acks.zero());
        store_acks.connect((store_acks + store_inc - store_dec).bits(ack_bits - 1, 0));

        if is_write_back {
            let victim_way = backend.victim_way;
            let victim_planned =
                mux_tree(victim_way, &queue.stage_vd) & mux_tree(victim_way, &stage_dt);
            let start_evict = settling
                & stage.miss
                & !t1_store
                & stage.cacheable_hit
                & !backend.fill_match
                & victim_planned;
            when!(start_evict => {
                evict_active.connect(one);
                evict_row.connect(mux_tree(victim_way, &queue.stage_rows));
                evict_set.connect(stage.view.set);
                evict_beat.connect(evict_beat.zero());
            });
            if line_beats == 1 {
                when!(evict_fire => evict_active.connect(zero));
            } else {
                when!(evict_fire => {
                    when! {
                        evict_beat.eq_uint((line_beats - 1) as u64) => evict_active.connect(zero),
                        _ => {
                            evict_beat
                                .connect((evict_beat + evict_beat.one()).bits(word_off_bits - 1, 0));
                        }
                    }
                });
            }
            let evict_inc = evict_fire.mux(evict_acks.one(), evict_acks.zero());
            let evict_dec = evict_ack_fire.mux(evict_acks.one(), evict_acks.zero());
            evict_acks.connect((evict_acks + evict_inc - evict_dec).bits(evict_ack_bits - 1, 0));
            when!(settling & wb_store_hit => {
                wb_ack_valid.connect(one);
                wb_ack_user.connect(queue.stage_req.user);
                wb_ack_id.connect(queue.stage_req.id);
            });
            when!(wb_ack_fire => {
                wb_ack_valid.connect(zero);
                t1_store_sent.connect(one);
            });
        }

        when!(store_update => store_write_pending.connect(one));
        when!(store_write_pending => store_write_landed.connect(one));
        when!(store_fire => t1_store_sent.connect(one));
        let t1_retire = promote | slot_done;
        when!(t1_retire => {
            t1_store_sent.connect(zero);
            store_write_pending.connect(zero);
            store_write_landed.connect(zero);
        });
    }
}
