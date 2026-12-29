remu_macro::mod_prv!(miss, refill, storage);

use nzea::{Domain, Value};

use super::config::CacheParameter;
use super::lookup::addr_view;
use super::replace::ReplacementState;
use miss::MissTracker;
use refill::RefillEngine;
use storage::CacheStorage;

pub(crate) struct CacheBackendInputs<'a> {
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

pub(crate) struct CacheBackendOutputs<'a> {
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

pub(crate) fn build_cache_backend<'a>(
    domain: Domain<'a>,
    parameter: &CacheParameter,
    inp: CacheBackendInputs<'a>,
) -> CacheBackendOutputs<'a> {
    let c = domain.circuit();
    let replacement = ReplacementState::new(domain, &parameter.config);
    let refill = RefillEngine::new(domain, parameter);
    let busy = refill.busy();
    let installing = refill.installing();
    let misses = MissTracker::new(domain, parameter);

    let stage = addr_view(parameter, inp.stage_addr);
    let hit = replacement.delay_hit(inp.hit, stage.set, inp.hit_way);
    let reserved = misses.active_way(busy);
    let victim = replacement.victim(stage.set, &inp.vd, reserved);
    let fill = misses.lookup(parameter, stage, inp.miss_cacheable, &refill);

    let start = misses.start(parameter, busy, inp.engine_free);
    refill.advance(&start, &inp);

    let install = misses.active_way(installing);
    let row = misses.installed_row(refill.line());
    let storage = CacheStorage::new(domain, parameter, &inp, install, row);

    misses.advance(start.valid, &inp, stage, victim, fill.matched);
    replacement.advance(install, hit);

    CacheBackendOutputs {
        rd_rows: storage.rows,
        vd_bits: storage.valid,
        dt_bits: storage.dirty,
        fill_match: fill.matched,
        fill_ready: fill.ready,
        fill_data: fill.data,
        victim_way: victim,
        busy,
        bottom_req_valid: refill.req_valid,
        bottom_req_addr: refill.req_addr,
        bottom_req_wdata: c.uint(0, parameter.data_width),
        bottom_req_wen: c.uint(0, 1),
        bottom_req_wstrb: c.uint(0, parameter.data_width / 8),
        bottom_req_user: c.uint(0, parameter.user_width),
        bottom_req_id: c.uint(0, parameter.id_width),
        bottom_resp_ready: refill.resp_ready,
    }
}
