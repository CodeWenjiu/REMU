use super::{gcd_u32, pad_uint};
use nzea::{
    Circuit, Generator,
    Type::{Bool, Clock},
    bundle, interface, mux_lookup, when,
};
use remu_platform::{MTIME_OFF, MTIMECMP_OFF};
use rtl_common::arith::{add_wrap, ceil_log2, const_uint, sub_wrap};
use rtl_common::fabric::{LiteBus, LiteBusShape};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClintParameter {
    pub width: u32,
    pub user_width: u32,
    pub id_width: u32,
    pub base: u64,
    pub clock_hz: u32,
    pub time_hz: u32,
}

impl ClintParameter {
    pub fn new(
        width: u32,
        user_width: u32,
        id_width: u32,
        base: u64,
        clock_hz: u32,
        time_hz: u32,
    ) -> Self {
        let parameter = Self {
            width,
            user_width,
            id_width,
            base,
            clock_hz,
            time_hz,
        };
        parameter.validate();
        parameter
    }

    #[track_caller]
    pub fn validate(&self) {
        assert!(
            (32..=64).contains(&self.width),
            "width must be in 32..=64, got {}",
            self.width
        );
        assert!(self.user_width >= 1, "user_width must be >= 1");
        assert!(self.id_width >= 1, "id_width must be >= 1");
        assert!(self.clock_hz > 0, "clock_hz must be positive");
        assert!(self.time_hz > 0, "time_hz must be positive");
        assert!(
            self.time_hz <= self.clock_hz,
            "time_hz {} cannot exceed clock_hz {}",
            self.time_hz,
            self.clock_hz
        );
    }
}

bundle! {
    pub struct ClintPins() {
        timer_interrupt: Bool,
    }
}

interface! {
    pub struct ClintIo(p: ClintParameter) {
        #[clock]
        clock: Input(Clock),
        #[reset(active_low)]
        reset_n as "resetN": Input(Bool),
        time_reset_n as "timeResetN": Input(Bool),
        bus: Input(LiteBus(LiteBusShape::new(p.width, p.user_width, p.id_width, true))),
        boundary: Output(ClintPins()),
    }
}

pub struct Clint(pub ClintParameter);

impl Clint {
    pub fn new(
        width: u32,
        user_width: u32,
        id_width: u32,
        base: u64,
        clock_hz: u32,
        time_hz: u32,
    ) -> Self {
        Self(ClintParameter::new(
            width, user_width, id_width, base, clock_hz, time_hz,
        ))
    }
}

impl Generator for Clint {
    const NAME: &'static str = "Clint";
    type Io<'a> = ClintIo<'a>;

    fn parameters(&self) -> ClintParameter {
        self.0
    }

    fn validate_parameters(&self) {
        self.0.validate();
    }

    #[nzea::named]
    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let p = self.0;
        let width = p.width;
        let unit_hz = gcd_u32(p.clock_hz, p.time_hz);
        let divisor = p.clock_hz / unit_hz;
        let step = p.time_hz / unit_hz;

        let time_domain = c.domain(io.clock, !io.time_reset_n);
        let mtime = time_domain.reg_init(c.uint(0, 64));
        let mtimecmp = time_domain.reg_init(const_uint(c, u64::MAX, 64));
        let next_time_init = if divisor == 1 { 1u64 } else { 0u64 };
        let next_time = time_domain.reg_init(c.uint(next_time_init, 64));
        let tick = if divisor == 1 {
            c.uint(1, 1)
        } else {
            let phase_width = ceil_log2(divisor);
            let phase = time_domain.reg_init(const_uint(c, u64::from(step), phase_width));
            let threshold = const_uint(c, u64::from(divisor - step), phase_width);
            let advance = if step == 1 {
                phase.eq(threshold)
            } else {
                phase.geq(threshold)
            };
            let phase_advance = if step == 1 {
                c.uint(0, phase_width)
            } else {
                sub_wrap(phase, threshold, phase_width)
            };
            let phase_inc = add_wrap(
                phase,
                const_uint(c, u64::from(step), phase_width),
                phase_width,
            );
            when! {
                advance => phase.connect(phase_advance),
                _ => phase.connect(phase_inc),
            }
            advance
        };

        let mut words = Vec::with_capacity(4);
        for chunk in 0..4 {
            let low = chunk * 16;
            let word = next_time.bits(low + 15, low);
            let advance = if low == 0 {
                tick
            } else {
                let ones = (1u64 << low) - 1;
                tick & next_time.bits(low - 1, 0).eq_uint(ones)
            };
            let incremented = add_wrap(word, c.uint(1, 16), 16);
            words.push(advance.mux(incremented, word));
        }
        let combined = words
            .into_iter()
            .rev()
            .reduce(|hi, lo| hi.cat(lo))
            .expect("four time words");
        next_time.connect(combined);
        mtime.connect(next_time);

        let bus_domain = c.current_domain();
        let busy = bus_domain.reg_init(c.uint(0, 1));
        let resp_user = bus_domain.reg_init(c.uint(0, p.user_width));
        let resp_id = bus_domain.reg_init(c.uint(0, p.id_width));
        let resp_data = bus_domain.reg_init(c.uint(0, width));

        let LiteBus { req, resp } = *io.bus;
        let ready = !busy;
        req.ready.connect(ready);
        resp.valid.connect(busy);
        resp.bits.data.connect(resp_data);
        resp.bits.user.connect(resp_user);
        resp.bits.id.connect(resp_id);

        let addr = req.bits.addr;
        let cmp_lo_addr = const_uint(c, p.base.wrapping_add(MTIMECMP_OFF as u64), width);
        let cmp_hi_addr = const_uint(c, p.base.wrapping_add(MTIMECMP_OFF as u64 + 4), width);
        let mtime_lo_addr = const_uint(c, p.base.wrapping_add(MTIME_OFF as u64), width);
        let mtime_hi_addr = const_uint(c, p.base.wrapping_add(MTIME_OFF as u64 + 4), width);
        let req_fire = req.valid & ready;
        let write = req_fire & req.bits.wen();
        let write_lo = write & addr.eq(cmp_lo_addr);
        let write_hi = write & addr.eq(cmp_hi_addr);

        let cmp_hi = mtimecmp.bits(63, 32);
        let cmp_lo = mtimecmp.bits(31, 0);
        let mtime_hi = mtime.bits(63, 32);
        let mtime_lo = mtime.bits(31, 0);
        let wdata_lo = req.bits.wdata().bits(31, 0);
        let next_cmp_hi = write_hi.mux(wdata_lo, cmp_hi);
        let next_cmp_lo = write_lo.mux(wdata_lo, cmp_lo);
        mtimecmp.connect(next_cmp_hi.cat(next_cmp_lo));

        let next_hi = next_time.bits(63, 32);
        let next_lo = next_time.bits(31, 0);
        let hi_past = write_hi.mux(next_hi.gt(wdata_lo), next_hi.gt(cmp_hi));
        let hi_equal = write_hi.mux(next_hi.eq(wdata_lo), next_hi.eq(cmp_hi));
        let lo_due = write_lo.mux(next_lo.geq(wdata_lo), next_lo.geq(cmp_lo));
        let timer_interrupt = time_domain.reg_init(c.uint(0, 1));
        timer_interrupt.connect(hi_past | (hi_equal & lo_due));

        let read_data = mux_lookup(
            addr,
            c.uint(0, width),
            &[
                (cmp_lo_addr, pad_uint(cmp_lo, width)),
                (cmp_hi_addr, pad_uint(cmp_hi, width)),
                (mtime_lo_addr, pad_uint(mtime_lo, width)),
                (mtime_hi_addr, pad_uint(mtime_hi, width)),
            ],
        );

        when!(req_fire => {
            resp_user.connect(req.bits.user);
            resp_id.connect(req.bits.id);
            busy.connect(c.uint(1, 1));
            when!(!req.bits.wen() => resp_data.connect(read_data));
        });
        when!(busy & resp.ready => busy.connect(c.uint(0, 1)));

        io.boundary.timer_interrupt.connect(timer_interrupt);
    }
}
