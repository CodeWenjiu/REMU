use nzea::{Domain, Type::UInt, Value, mux_case, when};

use super::config::{CacheConfig, LFSR_BITS, Replacement};

#[derive(Clone, Copy)]
pub(crate) struct WaySelect<'a> {
    pub valid: Value<'a>,
    pub set: Value<'a>,
    pub way: Value<'a>,
}

enum PolicyState<'a> {
    Plru { trees: Value<'a> },
    Random { lfsr: Value<'a> },
    Nmru { mru: Value<'a>, lfsr: Value<'a> },
}

pub(crate) struct ReplacementState<'a> {
    domain: Domain<'a>,
    sets: u32,
    ways: u32,
    way_bits: u32,
    state: PolicyState<'a>,
}

impl<'a> ReplacementState<'a> {
    pub(crate) fn new(domain: Domain<'a>, cfg: &CacheConfig) -> Self {
        let c = domain.circuit();
        let sets = cfg.sets;
        let ways = cfg.ways;
        let way_bits = cfg.way_bits();
        let state = match cfg.replacement {
            Replacement::Plru => {
                let bits = ways - 1;
                let trees = domain.reg("replTrees", UInt(bits).vector(sets));
                PolicyState::Plru { trees }
            }
            Replacement::Random => {
                let lfsr = domain.reg_init("replLfsr", c.uint(1, LFSR_BITS));
                PolicyState::Random { lfsr }
            }
            Replacement::Nmru => {
                let mru = domain.reg("replMru", UInt(way_bits).vector(sets));
                let lfsr = domain.reg_init("replLfsr", c.uint(1, LFSR_BITS));
                PolicyState::Nmru { mru, lfsr }
            }
        };
        Self {
            domain,
            sets,
            ways,
            way_bits,
            state,
        }
    }

    pub(crate) fn victim(
        &self,
        set: Value<'a>,
        valids: &[Value<'a>],
        reserved: WaySelect<'a>,
    ) -> Value<'a> {
        let reserved_here = reserved.valid & reserved.set.eq(set);
        let free: Vec<_> = (0..self.ways)
            .map(|w| {
                let way = reserved.way.uint_like(w as u64);
                let occupied = valids[w as usize] | (reserved_here & reserved.way.eq(way));
                (!occupied, way)
            })
            .collect();
        let free_way = mux_case(reserved.way.zero(), &free);
        let has_free = free
            .iter()
            .fold(reserved.valid.zero(), |acc, &(available, _)| {
                acc | available
            });
        has_free.mux(free_way, self.policy_way(set))
    }

    pub(crate) fn delay_hit(
        &self,
        hit: Value<'a>,
        set: Value<'a>,
        way: Value<'a>,
    ) -> WaySelect<'a> {
        let domain = self.domain;
        let valid = domain.reg_init("touchPending", hit.zero());
        valid.connect(hit);
        WaySelect {
            valid,
            set: domain.reg_enable("touchSet", set, hit),
            way: domain.reg_enable("touchWay", way, hit),
        }
    }

    pub(crate) fn advance(&self, install: WaySelect<'a>, hit: WaySelect<'a>) {
        when(install.valid, || self.touch(install.set, install.way));
        when(hit.valid, || self.touch(hit.set, hit.way));
        self.reset();
    }

    fn reset(&self) {
        let c = self.domain.circuit();
        match &self.state {
            PolicyState::Plru { trees } => {
                let zero = c.uint(0, self.ways - 1);
                when(self.domain.reset(), || {
                    for s in 0..self.sets {
                        trees.index(s).connect(zero);
                    }
                });
            }
            PolicyState::Random { .. } => {}
            PolicyState::Nmru { mru, .. } => {
                let zero = c.uint(0, self.way_bits);
                when(self.domain.reset(), || {
                    for s in 0..self.sets {
                        mru.index(s).connect(zero);
                    }
                });
            }
        }
    }

    fn policy_way(&self, set: Value<'a>) -> Value<'a> {
        match &self.state {
            PolicyState::Plru { trees } => plru_victim(trees.at(set), self.ways),
            PolicyState::Random { lfsr } => lfsr.bits(self.way_bits - 1, 0),
            PolicyState::Nmru { mru, lfsr } => {
                let raw = lfsr.bits(self.way_bits - 1, 0);
                let candidate = raw % raw.uint_like((self.ways - 1) as u64);
                let bumped = (candidate + candidate.one()).bits(self.way_bits - 1, 0);
                let mru_way = mru.at(set);
                candidate.geq(mru_way).mux(bumped, candidate)
            }
        }
    }

    fn touch(&self, set: Value<'a>, touched: Value<'a>) {
        match &self.state {
            PolicyState::Plru { trees } => {
                let next = plru_next(trees.at(set), touched, self.ways);
                for s in 0..self.sets {
                    when(set.eq_uint(s as u64), || {
                        trees.index(s).connect(next);
                    });
                }
            }
            PolicyState::Random { lfsr } => {
                lfsr.connect(lfsr_next(*lfsr));
            }
            PolicyState::Nmru { mru, lfsr } => {
                for s in 0..self.sets {
                    when(set.eq_uint(s as u64), || {
                        mru.index(s).connect(touched);
                    });
                }
                lfsr.connect(lfsr_next(*lfsr));
            }
        }
    }
}

fn lfsr_next<'a>(lfsr: Value<'a>) -> Value<'a> {
    ((lfsr << 2u32) + lfsr + lfsr.one()).bits(LFSR_BITS - 1, 0)
}

fn plru_victim<'a>(state: Value<'a>, n: u32) -> Value<'a> {
    if n > 2 {
        let log = n.ilog2();
        let right = 1u32 << (log - 1);
        let left = n - right;
        let left_older = state.bit(n - 2);
        let right_way = plru_victim(state.bits(right - 2, 0), right);
        if left > 1 {
            let left_way = plru_victim(state.bits(n - 3, right - 1), left);
            left_older.cat(left_older.mux(left_way, right_way))
        } else {
            left_older.cat(left_older.mux(left_older.zero(), right_way))
        }
    } else if n == 2 {
        state.bit(0)
    } else {
        state.circuit().uint(0, 1)
    }
}

fn plru_next<'a>(state: Value<'a>, touch: Value<'a>, n: u32) -> Value<'a> {
    if n > 2 {
        let log = n.ilog2();
        let right = 1u32 << (log - 1);
        let left = n - right;
        let left_older = !touch.bit(log - 1);
        let right_next = plru_next(
            state.bits(right - 2, 0),
            touch.bits(right.ilog2() - 1, 0),
            right,
        );
        if left > 1 {
            let left_state = state.bits(n - 3, right - 1);
            let left_next = plru_next(left_state, touch.bits(left.ilog2() - 1, 0), left);
            left_older
                .cat(left_older.mux(left_state, left_next))
                .cat(left_older.mux(right_next, state.bits(right - 2, 0)))
        } else {
            left_older.cat(left_older.mux(right_next, state.bits(right - 2, 0)))
        }
    } else if n == 2 {
        !touch.bit(0)
    } else {
        state.circuit().uint(0, 1)
    }
}
