use nzea::{
    Circuit, Decoupled, Generator,
    Type::{Bool, Clock},
    interface, mux_tree, when,
};
use rtl_common::arith::{add_wrap, const_uint, sub_wrap};
use rtl_common::stat::{StatRegion, StatScope};

const WIDE: u32 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BenchTimerParameter {
    pub width: u32,
    pub user_width: u32,
    pub id_width: u32,
    pub base: u64,
    pub size: u64,
}

impl BenchTimerParameter {
    pub fn new(width: u32, user_width: u32, id_width: u32, base: u64, size: u64) -> Self {
        let parameter = Self {
            width,
            user_width,
            id_width,
            base,
            size,
        };
        parameter.validate();
        parameter
    }

    #[track_caller]
    pub fn validate(&self) {
        assert!(
            (5..=64).contains(&self.width),
            "width must be in 5..=64, got {}",
            self.width
        );
        assert!(self.user_width >= 1, "user_width must be >= 1");
        assert!(self.id_width >= 1, "id_width must be >= 1");
        assert!(self.size >= 0x1c, "size must hold the six registers");
    }
}

interface! {
    pub struct BenchTimerIo(p: BenchTimerParameter) {
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        bus: Input(rtl_common::signals::lite_bus(p.width, p.user_width, p.id_width, true)),
    }
}

pub struct BenchTimer(pub BenchTimerParameter);

impl BenchTimer {
    pub fn new(width: u32, user_width: u32, id_width: u32, base: u64, size: u64) -> Self {
        Self(BenchTimerParameter::new(
            width, user_width, id_width, base, size,
        ))
    }
}

impl Generator for BenchTimer {
    const NAME: &'static str = "BenchTimer";
    type Io<'a> = BenchTimerIo<'a>;

    fn parameters(&self) -> BenchTimerParameter {
        self.0
    }

    fn validate_parameters(&self) {
        self.0.validate();
    }

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let p = self.0;
        let domain = c.domain(io.clock, !io.reset_n);
        let width = p.width;

        let running = domain.reg_init("running", c.uint(0, 1));
        let seed = domain.reg_init("seed", c.uint(0, 1));
        let warm = domain.reg_init("warm", c.uint(1, 1));
        let counter = domain.reg_init("counter", c.uint(1, WIDE));
        let steps = domain.reg_init("steps", c.uint(0, WIDE));
        let last = domain.reg_init("last", c.uint(0, WIDE));
        let max_cycles = domain.reg_init("maxCycles", c.uint(0, WIDE));
        let min_cycles = domain.reg_init("minCycles", const_uint(c, u64::MAX, WIDE));
        let sum = domain.reg_init("sum", c.uint(0, WIDE));

        let resp_valid = domain.reg_init("respValid", c.uint(0, 1));
        let resp_write = domain.reg_init("respWrite", c.uint(0, 1));
        let resp_data = domain.reg_init("respData", c.uint(0, width));
        let resp_user = domain.reg_init("respUser", c.uint(0, p.user_width));
        let resp_id = domain.reg_init("respId", c.uint(0, p.id_width));

        let req = Decoupled::bind(io.bus.field("req"));
        let resp = Decoupled::bind(io.bus.field("resp"));

        let ready = (!resp_valid | resp.ready) & io.reset_n;
        req.ready.connect(ready);
        let fire = req.valid & ready;
        let req_addr = req.bits.field("addr");
        let base_addr = const_uint(c, p.base, width);
        let offset = sub_wrap(req_addr, base_addr, width);
        let is_write = req.bits.field("wen");
        let start_addr = const_uint(c, p.base.wrapping_add(0), width);
        let stop_addr = const_uint(c, p.base.wrapping_add(4), width);
        let start_write = is_write & req_addr.eq(start_addr);
        let stop_write = is_write & req_addr.eq(stop_addr);
        let start = fire & start_write;
        let stop = fire & stop_write;
        let measured = fire & stop_write & !warm;

        let one64 = c.uint(1, WIDE);
        let zero64 = c.uint(0, WIDE);
        let interval = seed.mux(one64, counter);
        let raise_max = seed.mux(max_cycles.eq(zero64), counter.gt(max_cycles));
        let lower_min = seed.mux(min_cycles.gt(one64), counter.lt(min_cycles));

        seed.connect(start);
        when(running | seed, || {
            counter.connect(add_wrap(interval, one64, WIDE));
        });
        when(start, || {
            running.connect(c.uint(1, 1));
        });
        when(stop, || {
            running.connect(c.uint(0, 1));
            warm.connect(c.uint(0, 1));
        });
        when(measured, || {
            last.connect(interval);
            steps.connect(add_wrap(steps, one64, WIDE));
            sum.connect(add_wrap(sum, interval, WIDE));
            when(raise_max, || {
                max_cycles.connect(interval);
            });
            when(lower_min, || {
                min_cycles.connect(interval);
            });
        });

        let read_index = offset.bits(4, 2);
        let read_full = mux_tree(
            read_index,
            &[
                zero64, zero64, steps, last, max_cycles, min_cycles, sum, zero64,
            ],
        );
        let read_data = read_full.bits(width - 1, 0);

        when(fire, || {
            resp_valid.connect(c.uint(1, 1));
            resp_write.connect(is_write);
            resp_data.connect(read_data);
            resp_user.connect(req.bits.field("user"));
            resp_id.connect(req.bits.field("id"));
        })
        .otherwise(|| {
            when(resp_valid & resp.ready, || {
                resp_valid.connect(c.uint(0, 1));
            });
        });

        resp.valid.connect(resp_valid);
        resp.bits
            .field("data")
            .connect(resp_write.mux(c.uint(0, width), resp_data));
        resp.bits.field("user").connect(resp_user);
        resp.bits.field("id").connect(resp_id);

        if rtl_common::stat::active() {
            let stats = StatScope::root().child("bench_timer");
            let region = StatRegion::new("bus", "Off-chip bus residency");
            let enabled = c.uint(1, 1);

            let steps_stat = stats.stat(
                c,
                io.clock,
                io.reset_n,
                "steps",
                &region,
                "control steps the timer recorded",
            );
            steps_stat.set(enabled, steps);
            let last_stat = stats.stat(
                c,
                io.clock,
                io.reset_n,
                "last",
                &region,
                "last control step, in cycles",
            );
            last_stat.set(enabled, last);
            let max_stat = stats.stat(
                c,
                io.clock,
                io.reset_n,
                "max",
                &region,
                "longest control step, in cycles",
            );
            max_stat.set(enabled, max_cycles);
            let min_stat = stats.stat(
                c,
                io.clock,
                io.reset_n,
                "min",
                &region,
                "shortest control step, in cycles",
            );
            min_stat.set(enabled, min_cycles);
            let sum_stat = stats.stat(
                c,
                io.clock,
                io.reset_n,
                "sum",
                &region,
                "sum of the recorded control steps, in cycles",
            );
            sum_stat.set(enabled, sum);

            let count_bucket = (0..32u32).fold(c.uint(0, 5), |acc, index| {
                counter
                    .geq(const_uint(c, 1u64 << index, WIDE))
                    .mux(c.uint(u64::from(index), 5), acc)
            });
            let bucket = seed.mux(c.uint(0, 5), count_bucket);
            let mut buckets = Vec::with_capacity(32);
            for index in 0..32u32 {
                buckets.push(stats.stat(
                    c,
                    io.clock,
                    io.reset_n,
                    &format!("bucket_{index:02}"),
                    &region,
                    &bucket_doc(index),
                ));
            }
            for (index, handle) in buckets.iter().enumerate() {
                let cond = measured & bucket.eq_uint(index as u64);
                handle.set(cond, add_wrap(handle.value(), one64, WIDE));
            }
        }
    }
}

fn bucket_doc(index: u32) -> String {
    let lower = 1u64 << index;
    if index == 31 {
        format!("measured steps of {lower} cycles or more")
    } else {
        let upper = (1u64 << (index + 1)) - 1;
        format!("measured steps of {lower} to {upper} cycles")
    }
}
