use nzea::{Circuit, Domain, Type::UInt, Value, mux_case, mux_tree};

use super::config::{CacheParameter, log2_ceil};
use super::lookup::{addr_view, concat_low_first, line_base, word_aligned};
use super::replace::ReplacementState;

pub(crate) struct BankInputs<'a> {
    pub rd_addr: Value<'a>,
    pub rd_en: Value<'a>,
    pub stage_addr: Value<'a>,
    pub vd: Vec<Value<'a>>,
    pub miss: Value<'a>,
    pub miss_cacheable: Value<'a>,
    pub hit: Value<'a>,
    pub hit_way: Value<'a>,
    pub wr_valid: Value<'a>,
    pub wr_dirty: Value<'a>,
    pub wr_set: Value<'a>,
    pub wr_way: Value<'a>,
    pub wr_data: Value<'a>,
    pub ack: Value<'a>,
    pub engine_free: Value<'a>,
    pub bottom_req_ready: Value<'a>,
    pub bottom_resp_valid: Value<'a>,
    pub bottom_resp_data: Value<'a>,
}

pub(crate) struct BankOutputs<'a> {
    pub rd_rows: Vec<Value<'a>>,
    pub vd_bits: Vec<Value<'a>>,
    pub dt_bits: Vec<Value<'a>>,
    pub fill_match: Value<'a>,
    pub fill_ready: Value<'a>,
    pub fill_data: Value<'a>,
    pub victim_way: Value<'a>,
    pub busy: Value<'a>,
    pub bottom_req_valid: Value<'a>,
    pub bottom_req_addr: Value<'a>,
    pub bottom_req_wdata: Value<'a>,
    pub bottom_req_wen: Value<'a>,
    pub bottom_req_wstrb: Value<'a>,
    pub bottom_req_user: Value<'a>,
    pub bottom_req_id: Value<'a>,
    pub bottom_resp_ready: Value<'a>,
}

pub(crate) fn build_bank<'a>(
    c: &'a Circuit,
    domain: Domain<'a>,
    reset: Value<'a>,
    parameter: &CacheParameter,
    inp: BankInputs<'a>,
) -> BankOutputs<'a> {
    let cfg = &parameter.config;
    let addr_width = parameter.addr_width;
    let data_width = parameter.data_width;
    let user_width = parameter.user_width;
    let id_width = parameter.id_width;
    let outstanding = parameter.outstanding;
    let sets = cfg.sets;
    let ways = cfg.ways;
    let index_bits = cfg.index_bits();
    let way_bits = cfg.way_bits();
    let tag_bits = cfg.tag_bits(addr_width);
    let line_beats = cfg.line_beats(data_width);
    let row_width = cfg.row_width(addr_width);
    let word_width = cfg.word_off_bits(data_width).max(1);
    let cnt_w = log2_ceil(line_beats + 1);
    let zero = c.uint(0, 1);
    let one = c.uint(1, 1);

    let rd_view = addr_view(c, cfg, addr_width, data_width, inp.rd_addr);

    let repl = ReplacementState::new(c, domain, reset, sets, ways, cfg.replacement);

    let idle = c.uint(0, 3);
    let run = c.uint(1, 3);
    let finish = c.uint(2, 3);
    let settle = c.uint(3, 3);
    let refill_state = domain.reg_init("refillState", idle);
    let refill_addr = domain.reg_init("refillAddr", c.uint(0, addr_width));
    let refill_uncached = domain.reg_init("refillUncached", zero);
    let refill_sent = domain.reg_init("refillSent", c.uint(0, cnt_w));
    let refill_recv = domain.reg_init("refillRecv", c.uint(0, cnt_w));
    let beats: Vec<Value<'a>> = (0..line_beats)
        .map(|i| domain.reg(&format!("refillBeat{i}"), UInt(data_width)))
        .collect();

    let word_bytes = data_width / 8;
    let total = refill_uncached.mux(c.uint(1, cnt_w), c.uint(line_beats as u64, cnt_w));
    let depth = c.uint(line_beats.min(outstanding) as u64, cnt_w);
    let room = (refill_sent - refill_recv).bits(cnt_w - 1, 0).lt(depth);
    let issue = refill_state.eq(run) & refill_sent.lt(total) & room;
    let beat_offsets: Vec<_> = (0..line_beats)
        .map(|i| c.uint((i * word_bytes) as u64, addr_width))
        .collect();
    let beat_offset = mux_tree(refill_sent, &beat_offsets);
    let refill_req_valid = issue;
    let refill_req_addr = (refill_addr + beat_offset).bits(addr_width - 1, 0);
    let refill_req_wdata = c.uint(0, data_width);
    let refill_req_wen = zero;
    let refill_req_wstrb = c.uint(0, data_width / 8);
    let refill_req_user = c.uint(0, user_width);
    let refill_req_id = c.uint(0, id_width);
    let refill_resp_ready = refill_state.eq(run);
    let refill_busy = refill_state.neq(idle);
    let refill_install = refill_state.eq(finish);
    let refill_line = concat_low_first(&beats);

    let miss_pending = domain.reg_init("missPending", zero);
    let miss_addr = domain.reg("missAddr", UInt(addr_width));
    let miss_set = domain.reg("missSet", UInt(index_bits));
    let miss_tag = domain.reg("missTag", UInt(tag_bits));
    let miss_way = domain.reg("missWay", UInt(way_bits));
    let miss_cacheable = domain.reg_init("missCacheable", zero);
    let run_set = domain.reg("runSet", UInt(index_bits));
    let run_tag = domain.reg("runTag", UInt(tag_bits));
    let run_way = domain.reg("runWay", UInt(way_bits));
    let run_cacheable = domain.reg_init("runCacheable", zero);
    let active_valid = domain.reg_init("activeValid", zero);
    let touch_pending = domain.reg_init("touchPending", zero);
    let touch_set = domain.reg("touchSet", UInt(index_bits));
    let touch_way = domain.reg("touchWay", UInt(way_bits));

    let stage_view = addr_view(c, cfg, addr_width, data_width, inp.stage_addr);
    let effective_vd: Vec<_> = (0..ways)
        .map(|w| {
            inp.vd[w as usize]
                | (refill_busy
                    & run_cacheable
                    & run_set.eq(stage_view.set)
                    & run_way.eq(c.uint(w as u64, way_bits)))
        })
        .collect();
    let free_cases: Vec<_> = (0..ways)
        .map(|w| (!effective_vd[w as usize], c.uint(w as u64, way_bits)))
        .collect();
    let free_way = mux_case(c.uint(0, way_bits), &free_cases);
    let has_free = effective_vd
        .iter()
        .map(|&v| !v)
        .fold(zero, |acc, not_v| acc | not_v);
    let victim = has_free.mux(free_way, repl.way(c, stage_view.set));

    let stage_line = inp.miss_cacheable.mux(
        line_base(c, cfg, addr_width, data_width, stage_view),
        word_aligned(c, cfg, addr_width, data_width, stage_view),
    );
    let stage_beat = inp
        .miss_cacheable
        .mux(stage_view.word, c.uint(0, word_width));
    let same_kind = inp.miss_cacheable.mux(run_cacheable, !run_cacheable);
    let active_match = active_valid & same_kind & refill_addr.eq(stage_line);
    let fill_match = active_match;
    let line_ready = !inp.miss_cacheable | refill_state.eq(idle);
    let fill_ready = active_match & refill_recv.gt(stage_beat.pad(cnt_w)) & line_ready;
    let line_words: Vec<_> = (0..line_beats)
        .map(|i| refill_line.bits((i + 1) * data_width - 1, i * data_width))
        .collect();
    let fill_data = mux_tree(stage_beat, &line_words);

    let miss_view = addr_view(c, cfg, addr_width, data_width, miss_addr);
    let miss_line = miss_cacheable.mux(
        line_base(c, cfg, addr_width, data_width, miss_view),
        word_aligned(c, cfg, addr_width, data_width, miss_view),
    );
    let refill_start = miss_pending & !refill_busy & inp.engine_free;
    let refill_start_addr = miss_line;
    let refill_start_uncached = !miss_cacheable;
    c.when(refill_start, || miss_pending.connect(zero));

    c.when(refill_state.eq(idle), || {
        c.when(refill_start, || {
            refill_addr.connect(refill_start_addr);
            refill_uncached.connect(refill_start_uncached);
            refill_sent.connect(c.uint(0, cnt_w));
            refill_recv.connect(c.uint(0, cnt_w));
            refill_state.connect(run);
        });
    });
    c.when(refill_state.eq(run), || {
        c.when(refill_req_valid & inp.bottom_req_ready, || {
            refill_sent.connect((refill_sent + c.uint(1, cnt_w)).bits(cnt_w - 1, 0));
        });
        c.when(inp.bottom_resp_valid, || {
            for i in 0..line_beats {
                c.when(refill_recv.eq(c.uint(i as u64, cnt_w)), || {
                    beats[i as usize].connect(inp.bottom_resp_data);
                });
            }
            refill_recv.connect((refill_recv + c.uint(1, cnt_w)).bits(cnt_w - 1, 0));
        });
        c.when(refill_sent.eq(total) & refill_recv.eq(total), || {
            refill_state.connect(finish);
        });
    });
    c.when(refill_state.eq(finish), || refill_state.connect(settle));
    c.when(refill_state.eq(settle), || refill_state.connect(idle));

    c.when(refill_start, || {
        active_valid.connect(one);
        run_set.connect(miss_set);
        run_tag.connect(miss_tag);
        run_way.connect(miss_way);
        run_cacheable.connect(miss_cacheable);
    });
    c.when(inp.ack, || active_valid.connect(zero));

    let install = refill_install & run_cacheable;
    let installed_row = run_tag.cat(refill_line);
    let wr_en = install | inp.wr_valid;
    let wr_set = install.mux(run_set, inp.wr_set);
    let wr_way = install.mux(run_way, inp.wr_way);
    let wr_data = install.mux(installed_row, inp.wr_data);
    let vd_wr_en = install;
    let vd_wr_set = run_set;
    let vd_wr_way = run_way;
    let vd_wr_val = one;
    let dt_wr_en = install | (inp.wr_valid & inp.wr_dirty);
    let dt_wr_set = install.mux(run_set, inp.wr_set);
    let dt_wr_way = install.mux(run_way, inp.wr_way);
    let dt_wr_val = !install;

    let wr_cmd_en = domain.reg_init("wrCmdEn", zero);
    wr_cmd_en.connect(wr_en);
    let wr_cmd_set = domain.reg("wrCmdSet", UInt(index_bits));
    wr_cmd_set.connect(wr_set);
    let wr_cmd_way = domain.reg("wrCmdWay", UInt(way_bits));
    wr_cmd_way.connect(wr_way);
    let wr_row = domain.reg_enable("wrRow", wr_data, wr_en);

    let mut rd_rows: Vec<Value<'a>> = Vec::with_capacity(ways as usize);
    for w in 0..ways {
        let ram = domain.mem(&format!("rows{w}"), sets, UInt(row_width));
        let write_way = wr_cmd_en & wr_cmd_way.eq(c.uint(w as u64, way_bits));
        ram.writer.write(wr_cmd_set, wr_row, write_way);
        rd_rows.push(ram.reader.read(rd_view.set, inp.rd_en));
    }

    let valids = domain.reg("valids", UInt(ways).vector(sets));
    let zero_ways = c.uint(0, ways);
    let vd_row = valids.at(rd_view.set);
    let vd_bits: Vec<_> = (0..ways).map(|w| vd_row.bit(w)).collect();
    let vd_wr_en_r = domain.reg_init("vdWrEn", zero);
    vd_wr_en_r.connect(vd_wr_en);
    let vd_wr_set_r = domain.reg("vdWrSet", UInt(index_bits));
    vd_wr_set_r.connect(vd_wr_set);
    let vd_wr_way_r = domain.reg("vdWrWay", UInt(way_bits));
    vd_wr_way_r.connect(vd_wr_way);
    let vd_wr_val_r = domain.reg_init("vdWrVal", zero);
    vd_wr_val_r.connect(vd_wr_val);
    let one_ways = c.uint(1, ways);
    let vd_masks: Vec<_> = (0..ways)
        .map(|w| one_ways.shl_fixed(c.uint(w as u64, way_bits)))
        .collect();
    let vd_mask = mux_tree(vd_wr_way_r, &vd_masks);
    c.when(vd_wr_en_r, || {
        for s in 0..sets {
            c.when(vd_wr_set_r.eq(c.uint(s as u64, index_bits)), || {
                let bits = valids.index(s);
                valids
                    .index(s)
                    .connect(vd_wr_val_r.mux(bits | vd_mask, bits & !vd_mask));
            });
        }
    });
    c.when(reset, || {
        for s in 0..sets {
            valids.index(s).connect(zero_ways);
        }
    });

    let dirt = domain.reg("dirt", UInt(ways).vector(sets));
    let dt_row = dirt.at(rd_view.set);
    let dt_bits: Vec<_> = (0..ways).map(|w| dt_row.bit(w)).collect();
    let dt_wr_en_r = domain.reg_init("dtWrEn", zero);
    dt_wr_en_r.connect(dt_wr_en);
    let dt_wr_set_r = domain.reg("dtWrSet", UInt(index_bits));
    dt_wr_set_r.connect(dt_wr_set);
    let dt_wr_way_r = domain.reg("dtWrWay", UInt(way_bits));
    dt_wr_way_r.connect(dt_wr_way);
    let dt_wr_val_r = domain.reg_init("dtWrVal", zero);
    dt_wr_val_r.connect(dt_wr_val);
    let dt_mask = mux_tree(dt_wr_way_r, &vd_masks);
    c.when(dt_wr_en_r, || {
        for s in 0..sets {
            c.when(dt_wr_set_r.eq(c.uint(s as u64, index_bits)), || {
                let bits = dirt.index(s);
                dirt.index(s)
                    .connect(dt_wr_val_r.mux(bits | dt_mask, bits & !dt_mask));
            });
        }
    });
    c.when(reset, || {
        for s in 0..sets {
            dirt.index(s).connect(zero_ways);
        }
    });

    c.when(install, || repl.touch(c, run_set, run_way));
    c.when(inp.miss, || {
        c.when(!active_match, || {
            miss_pending.connect(one);
            miss_addr.connect(inp.stage_addr);
            miss_set.connect(stage_view.set);
            miss_tag.connect(stage_view.tag);
            miss_way.connect(victim);
            miss_cacheable.connect(inp.miss_cacheable);
        });
    });
    c.when(inp.hit, || {
        touch_pending.connect(one);
        touch_set.connect(stage_view.set);
        touch_way.connect(inp.hit_way);
    })
    .otherwise(|| touch_pending.connect(zero));
    c.when(touch_pending, || repl.touch(c, touch_set, touch_way));
    repl.reset(c);

    BankOutputs {
        rd_rows,
        vd_bits,
        dt_bits,
        fill_match,
        fill_ready,
        fill_data,
        victim_way: victim,
        busy: refill_busy,
        bottom_req_valid: refill_req_valid,
        bottom_req_addr: refill_req_addr,
        bottom_req_wdata: refill_req_wdata,
        bottom_req_wen: refill_req_wen,
        bottom_req_wstrb: refill_req_wstrb,
        bottom_req_user: refill_req_user,
        bottom_req_id: refill_req_id,
        bottom_resp_ready: refill_resp_ready,
    }
}
