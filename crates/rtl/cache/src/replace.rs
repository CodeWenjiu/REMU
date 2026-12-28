use nzea::{Circuit, Domain, Type::UInt, Value};

use super::config::Replacement;

enum PolicyState<'a> {
    Plru { trees: Value<'a> },
    Random { lfsr: Value<'a> },
    Nmru { mru: Value<'a>, lfsr: Value<'a> },
}

pub(crate) struct ReplacementState<'a> {
    sets: u32,
    ways: u32,
    set_bits: u32,
    way_bits: u32,
    reset: Value<'a>,
    state: PolicyState<'a>,
}

impl<'a> ReplacementState<'a> {
    pub(crate) fn new(
        c: &'a Circuit,
        domain: Domain<'a>,
        reset: Value<'a>,
        sets: u32,
        ways: u32,
        policy: Replacement,
    ) -> Self {
        let set_bits = sets.ilog2();
        let way_bits = ways.ilog2();
        let state = match policy {
            Replacement::Plru => {
                let bits = ways - 1;
                let trees = domain.reg("replTrees", UInt(bits).vector(sets));
                PolicyState::Plru { trees }
            }
            Replacement::Random => {
                assert!(way_bits <= 16, "random replacement needs way_bits <= 16");
                let lfsr = domain.reg_init("replLfsr", c.uint(1, 16));
                PolicyState::Random { lfsr }
            }
            Replacement::Nmru => {
                assert!(way_bits <= 16, "nmru replacement needs way_bits <= 16");
                let mru = domain.reg("replMru", UInt(way_bits).vector(sets));
                let lfsr = domain.reg_init("replLfsr", c.uint(1, 16));
                PolicyState::Nmru { mru, lfsr }
            }
        };
        Self {
            sets,
            ways,
            set_bits,
            way_bits,
            reset,
            state,
        }
    }

    pub(crate) fn reset(&self, c: &'a Circuit) {
        match &self.state {
            PolicyState::Plru { trees } => {
                let zero = c.uint(0, self.ways - 1);
                c.when(self.reset, || {
                    for s in 0..self.sets {
                        trees.index(s).connect(zero);
                    }
                });
            }
            PolicyState::Random { .. } => {}
            PolicyState::Nmru { mru, .. } => {
                let zero = c.uint(0, self.way_bits);
                c.when(self.reset, || {
                    for s in 0..self.sets {
                        mru.index(s).connect(zero);
                    }
                });
            }
        }
    }

    pub(crate) fn way(&self, c: &'a Circuit, set: Value<'a>) -> Value<'a> {
        match &self.state {
            PolicyState::Plru { trees } => plru_victim(c, trees.at(set), self.ways),
            PolicyState::Random { lfsr } => lfsr.bits(self.way_bits - 1, 0),
            PolicyState::Nmru { mru, lfsr } => {
                let raw = lfsr.bits(self.way_bits - 1, 0);
                let candidate = raw % c.uint((self.ways - 1) as u64, self.way_bits);
                let bumped = (candidate + c.uint(1, self.way_bits)).bits(self.way_bits - 1, 0);
                let mru_way = mru.at(set);
                candidate.geq(mru_way).mux(bumped, candidate)
            }
        }
    }

    pub(crate) fn touch(&self, c: &'a Circuit, set: Value<'a>, touched: Value<'a>) {
        match &self.state {
            PolicyState::Plru { trees } => {
                let next = plru_next(c, trees.at(set), touched, self.ways);
                for s in 0..self.sets {
                    c.when(set.eq(c.uint(s as u64, self.set_bits)), || {
                        trees.index(s).connect(next);
                    });
                }
            }
            PolicyState::Random { lfsr } => {
                lfsr.connect(lfsr_next(c, *lfsr));
            }
            PolicyState::Nmru { mru, lfsr } => {
                for s in 0..self.sets {
                    c.when(set.eq(c.uint(s as u64, self.set_bits)), || {
                        mru.index(s).connect(touched);
                    });
                }
                lfsr.connect(lfsr_next(c, *lfsr));
            }
        }
    }
}

fn lfsr_next<'a>(c: &'a Circuit, lfsr: Value<'a>) -> Value<'a> {
    ((lfsr << 2u32) + lfsr + c.uint(1, 16)).bits(15, 0)
}

fn plru_victim<'a>(c: &'a Circuit, state: Value<'a>, n: u32) -> Value<'a> {
    if n > 2 {
        let log = n.ilog2();
        let right = 1u32 << (log - 1);
        let left = n - right;
        let left_older = state.bit(n - 2);
        let right_way = plru_victim(c, state.bits(right - 2, 0), right);
        if left > 1 {
            let left_way = plru_victim(c, state.bits(n - 3, right - 1), left);
            left_older.cat(left_older.mux(left_way, right_way))
        } else {
            left_older.cat(left_older.mux(c.uint(0, 1), right_way))
        }
    } else if n == 2 {
        state.bit(0)
    } else {
        c.uint(0, 1)
    }
}

fn plru_next<'a>(c: &'a Circuit, state: Value<'a>, touch: Value<'a>, n: u32) -> Value<'a> {
    if n > 2 {
        let log = n.ilog2();
        let right = 1u32 << (log - 1);
        let left = n - right;
        let left_older = !touch.bit(log - 1);
        let right_next = plru_next(
            c,
            state.bits(right - 2, 0),
            touch.bits(right.ilog2() - 1, 0),
            right,
        );
        if left > 1 {
            let left_state = state.bits(n - 3, right - 1);
            let left_next = plru_next(c, left_state, touch.bits(left.ilog2() - 1, 0), left);
            left_older
                .cat(left_older.mux(left_state, left_next))
                .cat(left_older.mux(right_next, state.bits(right - 2, 0)))
        } else {
            left_older.cat(left_older.mux(right_next, state.bits(right - 2, 0)))
        }
    } else if n == 2 {
        !touch.bit(0)
    } else {
        c.uint(0, 1)
    }
}
