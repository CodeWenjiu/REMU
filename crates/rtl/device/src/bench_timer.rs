use nzea::{
    Circuit, Generator,
    Type::{Bool, Clock},
    Value, interface, mux_tree, when,
};
use rtl_common::arith::{add_wrap, const_uint, sub_wrap};
use rtl_common::fabric::{LiteBus, LiteBusShape};
use rtl_common::stat::{StatEvent, StatRegion, StatScope, sample, stats};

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
        #[clock]
        clock: Input(Clock),
        #[reset(active_low)]
        reset_n as "resetN": Input(Bool),
        bus: Input(LiteBus(LiteBusShape::new(p.width, p.user_width, p.id_width, true))),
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

    #[nzea::named]
    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let p = self.0;
        let width = p.width;

        let running = c.reg_init(c.uint(0, 1));
        let seed = c.reg_init(c.uint(0, 1));
        let warm = c.reg_init(c.uint(1, 1));
        let counter = c.reg_init(c.uint(1, WIDE));
        let steps = c.reg_init(c.uint(0, WIDE));
        let last = c.reg_init(c.uint(0, WIDE));
        let max_cycles = c.reg_init_named("maxCycles", c.uint(0, WIDE));
        let min_cycles = c.reg_init_named("minCycles", const_uint(c, u64::MAX, WIDE));
        let sum = c.reg_init(c.uint(0, WIDE));

        let resp_valid = c.reg_init(c.uint(0, 1));
        let resp_write = c.reg_init(c.uint(0, 1));
        let resp_data = c.reg_init(c.uint(0, width));
        let resp_user = c.reg_init(c.uint(0, p.user_width));
        let resp_id = c.reg_init(c.uint(0, p.id_width));

        let LiteBus { req, resp } = *io.bus;

        req.ready.connect((!resp_valid | resp.ready) & io.reset_n);
        let fire = req.fire();
        let req_addr = req.bits.addr;
        let base_addr = const_uint(c, p.base, width);
        let offset = sub_wrap(req_addr, base_addr, width);
        let is_write = req.bits.wen();
        let stop_addr = const_uint(c, p.base.wrapping_add(4), width);
        let start_write = is_write & req_addr.eq(base_addr);
        let stop_write = is_write & req_addr.eq(stop_addr);
        let start = fire & start_write;
        let stop = fire & stop_write;
        let measured = stop & !warm;

        let one64 = c.uint(1, WIDE);
        let zero64 = c.uint(0, WIDE);
        let interval = seed.mux(one64, counter);
        let raise_max = seed.mux(max_cycles.eq(zero64), counter.gt(max_cycles));
        let lower_min = seed.mux(min_cycles.gt(one64), counter.lt(min_cycles));

        seed.connect(start);
        when!(running | seed => counter.connect(add_wrap(interval, one64, WIDE)));
        when!(start => running.connect(c.uint(1, 1)));
        when!(stop => {
            running.connect(c.uint(0, 1));
            warm.connect(c.uint(0, 1));
        });
        when!(measured => {
            last.connect(interval);
            steps.connect(add_wrap(steps, one64, WIDE));
            sum.connect(add_wrap(sum, interval, WIDE));
            when!(raise_max => max_cycles.connect(interval));
            when!(lower_min => min_cycles.connect(interval));
        });

        let read_index = offset.bits(4, 2);
        let read_full = mux_tree(
            read_index,
            &[
                zero64, zero64, steps, last, max_cycles, min_cycles, sum, zero64,
            ],
        );
        let read_data = read_full.bits(width - 1, 0);

        when! {
            fire => {
                resp_valid.connect(c.uint(1, 1));
                resp_write.connect(is_write);
                resp_data.connect(read_data);
                resp_user.connect(req.bits.user);
                resp_id.connect(req.bits.id);
            }
            resp.fire() => resp_valid.connect(c.uint(0, 1)),
        }

        resp.valid.connect(resp_valid);
        resp.bits
            .data
            .connect(resp_write.mux(c.uint(0, width), resp_data));
        resp.bits.user.connect(resp_user);
        resp.bits.id.connect(resp_id);

        stats! {
            bench_timer.bus("Off-chip bus residency") {
                steps("control steps the timer recorded") => sample(steps),
                last("last control step, in cycles") => sample(last),
                max("longest control step, in cycles") => sample(max_cycles),
                min("shortest control step, in cycles") => sample(min_cycles),
                sum("sum of the recorded control steps, in cycles") => sample(sum),
                bucket => StepHistogram { interval, measured },
            }
        }
    }
}

struct StepHistogram<'a> {
    interval: Value<'a>,
    measured: Value<'a>,
}

impl StatEvent for StepHistogram<'_> {
    fn record(self, scope: &StatScope, region: &StatRegion, name: &str, _doc: &str) {
        let c = self.interval.circuit();
        let bucket = (1..32).fold(c.uint(0, 5), |acc, index| {
            self.interval
                .geq_uint(1u64 << index)
                .mux(c.uint(index, 5), acc)
        });
        for index in 0..32 {
            scope.count(
                &format!("{name}_{index:02}"),
                self.measured & bucket.eq_uint(u64::from(index)),
                region,
                &bucket_doc(index),
            );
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
