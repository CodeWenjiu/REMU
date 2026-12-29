use nzea::{
    BundleView, Domain,
    Type::{Bool, UInt},
    Value, bundle, when,
};

use super::CacheBackendInputs;
use super::refill::{RefillEngine, RefillStart};
use crate::config::CacheParameter;
use crate::lookup::{View, addr_view, refill_addr};
use crate::replace::WaySelect;

bundle! {
    struct Miss(p: &CacheParameter) {
        set: UInt(p.config.index_bits()),
        tag: UInt(p.config.tag_bits(p.addr_width)),
        way: UInt(p.config.way_bits()),
        cacheable: Bool,
    }
}

pub(super) struct Fill<'a> {
    pub matched: Value<'a>,
    pub ready: Value<'a>,
    pub data: Value<'a>,
}

pub(super) struct MissTracker<'a> {
    reset: Value<'a>,
    pending: Value<'a>,
    addr: Value<'a>,
    queued: BundleView<'a, Miss<'a>>,
    active: BundleView<'a, Miss<'a>>,
    active_valid: Value<'a>,
}

impl<'a> MissTracker<'a> {
    #[nzea::named]
    pub(super) fn new(domain: Domain<'a>, parameter: &CacheParameter) -> Self {
        let zero = domain.circuit().uint(0, 1);
        let _scope = domain.circuit().name_scope("miss");
        Self {
            reset: domain.reset(),
            pending: domain.reg_init(zero),
            addr: domain.reg(UInt(parameter.addr_width)),
            queued: Miss::view(domain.reg(Miss::ty(parameter))),
            active: Miss::view(domain.reg(Miss::ty(parameter))),
            active_valid: domain.reg_init(zero),
        }
    }

    pub(super) fn active_way(&self, enable: Value<'a>) -> WaySelect<'a> {
        WaySelect {
            valid: enable & self.active.cacheable,
            set: self.active.set,
            way: self.active.way,
        }
    }

    pub(super) fn installed_row(&self, line: Value<'a>) -> Value<'a> {
        self.active.tag.cat(line)
    }

    pub(super) fn lookup(
        &self,
        parameter: &CacheParameter,
        stage: View<'a>,
        cacheable: Value<'a>,
        refill: &RefillEngine<'a>,
    ) -> Fill<'a> {
        let addr = refill_addr(parameter, stage, cacheable);
        let beat = cacheable.mux(stage.word, stage.word.zero());
        let same_kind = cacheable.mux(self.active.cacheable, !self.active.cacheable);
        let matched = self.active_valid & same_kind & refill.addr.eq(addr);
        Fill {
            matched,
            ready: matched & refill.word_ready(cacheable, beat),
            data: refill.word(beat),
        }
    }

    pub(super) fn start(
        &self,
        parameter: &CacheParameter,
        busy: Value<'a>,
        engine_free: Value<'a>,
    ) -> RefillStart<'a> {
        let view = addr_view(parameter, self.addr);
        RefillStart {
            valid: self.pending & !busy & engine_free,
            addr: refill_addr(parameter, view, self.queued.cacheable),
            cacheable: self.queued.cacheable,
        }
    }

    pub(super) fn advance(
        &self,
        start: Value<'a>,
        inp: &CacheBackendInputs<'a>,
        stage: View<'a>,
        victim: Value<'a>,
        matched: Value<'a>,
    ) {
        let zero = self.pending.zero();
        let one = self.pending.one();
        when!(start => {
            self.pending.connect(zero);
            self.active_valid.connect(one);
            self.active.connect(self.queued);
        });
        when!(inp.ack => self.active_valid.connect(zero));
        when!(inp.miss & !matched => {
            self.pending.connect(one);
            self.addr.connect(inp.stage_addr);
            self.queued.set.connect(stage.set);
            self.queued.tag.connect(stage.tag);
            self.queued.way.connect(victim);
            self.queued.cacheable.connect(inp.miss_cacheable);
        });
        when!(self.reset => {
            self.queued.cacheable.connect(zero);
            self.active.cacheable.connect(zero);
        });
    }
}
