use nzea::{
    Circuit, Decoupled, Generator, Port,
    Type::{Bool, Clock, UInt},
    bundle, interface,
};
use rtl_common::arith::{add_wrap, const_uint, sub_wrap};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UartParameter {
    pub width: u32,
    pub user_width: u32,
    pub id_width: u32,
    pub clock_hz: u32,
    pub line_hz: u32,
}

impl UartParameter {
    pub fn new(width: u32, user_width: u32, id_width: u32, clock_hz: u32, line_hz: u32) -> Self {
        let parameter = Self {
            width,
            user_width,
            id_width,
            clock_hz,
            line_hz,
        };
        parameter.validate();
        parameter
    }

    #[track_caller]
    pub fn validate(&self) {
        assert_eq!(self.width, 32, "uart requires a 32-bit bus");
        assert!(self.user_width >= 1, "user_width must be >= 1");
        assert!(self.id_width >= 1, "id_width must be >= 1");
        assert!(self.clock_hz > 0, "clock_hz must be positive");
        assert!(self.line_hz > 0, "line_hz must be positive");
        assert!(
            self.clock_hz / self.line_hz >= 4,
            "a bit period of {} cycles is too short to shift a bit out (need >= 4)",
            self.clock_hz / self.line_hz
        );
    }

    fn bit_period(&self) -> u32 {
        self.clock_hz / self.line_hz
    }
}

bundle! {
    pub struct UartPins() {
        txd: Bool,
    }
}

interface! {
    pub struct UartIo(p: UartParameter) {
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        bus: Input(rtl_common::signals::lite_bus(p.width, p.user_width, p.id_width, true)),
        boundary: Output(UartPins::ty()),
    }
}

pub struct Uart(pub UartParameter);

impl Uart {
    pub fn new(width: u32, user_width: u32, id_width: u32, clock_hz: u32, line_hz: u32) -> Self {
        Self(UartParameter::new(
            width, user_width, id_width, clock_hz, line_hz,
        ))
    }

    pub fn module_name(&self) -> String {
        "Uart".to_string()
    }
}

impl Generator for Uart {
    const NAME: &'static str = "Uart";

    fn ports(&self) -> Vec<Port<'static>> {
        self.0.validate();
        UartIo::ports(self.0)
    }

    fn architecture(&self, c: &Circuit) {
        let p = self.0;
        p.validate();
        let io = UartIo::bind(c);
        let domain = c.domain(io.clock, !io.reset_n);
        let width = p.width;
        let bit_period = p.bit_period();
        let period_bits = u32::BITS - bit_period.leading_zeros();
        let period_const = const_uint(c, u64::from(bit_period), period_bits);
        let one_period = const_uint(c, 1, period_bits);
        let zero_period = c.uint(0, period_bits);
        let zero_bit = c.uint(0, 1);
        let one_bit = c.uint(1, 1);
        let zero_byte = c.uint(0, 8);

        let dlab = domain.reg_init("dlab", zero_bit);
        let divisor_low = domain.reg_init("divisorLow", zero_byte);
        let divisor_high = domain.reg_init("divisorHigh", zero_byte);
        let interrupt_enable = domain.reg_init("interruptEnable", zero_byte);
        let line_control = domain.reg_init("lineControl", c.uint(3, 8));
        let modem_control = domain.reg_init("modemControl", zero_byte);
        let transmit = domain.reg_init("transmit", zero_byte);
        let pending = domain.reg_init("pending", zero_bit);

        let shift = domain.reg_init("shift", c.uint(0, 10));
        let bit_reg = domain.reg_init("bit", c.uint(0, 4));
        let counter = domain.reg_init("counter", zero_period);
        let busy = domain.reg_init("busy", zero_bit);
        let tick = counter.eq(zero_period);

        c.when(!busy, || counter.connect(period_const))
            .otherwise(|| {
                c.when(!tick, || {
                    counter.connect(sub_wrap(counter, one_period, period_bits));
                })
                .otherwise(|| {
                    counter.connect(period_const);
                });
            });

        c.when(pending & !busy, || pending.connect(zero_bit));

        c.when(busy & tick, || {
            c.when(bit_reg.eq(c.uint(9, 4)), || busy.connect(zero_bit))
                .otherwise(|| {
                    shift.connect(zero_bit.cat(shift.bits(9, 1)));
                });
        })
        .otherwise(|| {
            c.when(!busy & pending, || {
                busy.connect(one_bit);
                shift.connect(one_bit.cat(transmit).cat(zero_bit));
            });
        });

        c.when(!busy, || bit_reg.connect(c.uint(0, 4)))
            .otherwise(|| {
                c.when(busy & tick, || {
                    bit_reg.connect(add_wrap(bit_reg, c.uint(1, 4), 4));
                });
            });

        let data_bit = shift.bit(0).eq(one_bit);
        let running_bit = bit_reg.eq(c.uint(9, 4)).mux(one_bit, data_bit);
        let framed_bit = bit_reg.eq(c.uint(0, 4)).mux(zero_bit, running_bit);
        let txd = (!busy).mux(one_bit, framed_bit);
        io.boundary.field("txd").connect(txd);

        let status = (!pending & !busy).cat(!pending).cat(c.uint(0, 6));
        let zero8 = c.uint(0, 8);
        let read_low = line_control.cat(zero8).cat(interrupt_enable).cat(zero8);
        let read_high = zero8.cat(zero8).cat(status).cat(modem_control);

        let bus_cycle = domain.reg_init("busCycle", c.uint(0, 2));
        let resp_user = domain.reg_init("respUser", c.uint(0, p.user_width));
        let resp_id = domain.reg_init("respId", c.uint(0, p.id_width));
        let resp_data = domain.reg_init("respData", c.uint(0, width));

        let req = Decoupled::bind(io.bus.field("req"));
        let resp = Decoupled::bind(io.bus.field("resp"));
        let local = req.bits.field("addr");
        let word = local.bits(3, 2);
        let word_lo = word.eq(c.uint(0, 2));
        let wdata = req.bits.field("wdata");
        let strobe = req.bits.field("wstrb");
        let data_byte0 = wdata.bits(7, 0);
        let data_byte1 = wdata.bits(15, 8);
        let data_byte3 = wdata.bits(31, 24);
        let strobe_byte0 = strobe.bit(0).eq(one_bit);
        let strobe_byte1 = strobe.bit(1).eq(one_bit);
        let strobe_byte3 = strobe.bit(3).eq(one_bit);
        let dlab_bit = wdata.bit(31).eq(one_bit);
        let read_data = word_lo.mux(read_low, read_high);

        let thr_write = req.bits.field("wen") & word_lo & !dlab & strobe_byte0;
        let req_ready = bus_cycle.eq(c.uint(0, 2)) & !(thr_write & pending);
        let req_fire = req.valid & req_ready;

        req.ready.connect(req_ready);
        resp.valid.connect(bus_cycle.eq(c.uint(3, 2)));
        resp.bits.field("data").connect(resp_data);
        resp.bits.field("user").connect(resp_user);
        resp.bits.field("id").connect(resp_id);

        c.when(req_fire, || {
            resp_user.connect(req.bits.field("user"));
            resp_id.connect(req.bits.field("id"));
            resp_data.connect(read_data);
            c.when(req.bits.field("wen"), || {
                c.when(word_lo, || {
                    c.when(strobe_byte0, || {
                        c.when(dlab, || divisor_low.connect(data_byte0))
                            .otherwise(|| {
                                transmit.connect(data_byte0);
                                pending.connect(one_bit);
                            });
                    });
                    c.when(strobe_byte1, || {
                        c.when(dlab, || divisor_high.connect(data_byte1))
                            .otherwise(|| interrupt_enable.connect(data_byte1));
                    });
                    c.when(strobe_byte3, || {
                        line_control.connect(data_byte3);
                        dlab.connect(dlab_bit);
                    });
                })
                .otherwise(|| {
                    c.when(strobe_byte0, || modem_control.connect(data_byte0));
                });
            });
            bus_cycle.connect(c.uint(1, 2));
        });
        c.when(bus_cycle.eq(c.uint(1, 2)), || {
            bus_cycle.connect(c.uint(2, 2));
        });
        c.when(bus_cycle.eq(c.uint(2, 2)), || {
            bus_cycle.connect(c.uint(3, 2));
        });
        c.when(bus_cycle.eq(c.uint(3, 2)) & resp.ready, || {
            bus_cycle.connect(c.uint(0, 2));
        });
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UartRxParameter {
    pub clock_hz: u32,
    pub line_hz: u32,
}

impl UartRxParameter {
    pub fn new(clock_hz: u32, line_hz: u32) -> Self {
        let parameter = Self { clock_hz, line_hz };
        parameter.validate();
        parameter
    }

    #[track_caller]
    pub fn validate(&self) {
        assert!(self.clock_hz > 0, "clock_hz must be positive");
        assert!(self.line_hz > 0, "line_hz must be positive");
        assert!(
            self.clock_hz / self.line_hz >= 4,
            "a bit period of {} cycles is too short to sample its centre (need >= 4)",
            self.clock_hz / self.line_hz
        );
    }

    fn bit_period(&self) -> u32 {
        self.clock_hz / self.line_hz
    }
}

interface! {
    pub struct UartRxIo(p: UartRxParameter) {
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        rxd: Input(Bool),
        data: Output(UInt(8)),
        valid: Output(Bool),
    }
}

pub struct UartRx(pub UartRxParameter);

impl UartRx {
    pub fn new(clock_hz: u32, line_hz: u32) -> Self {
        Self(UartRxParameter::new(clock_hz, line_hz))
    }

    pub fn module_name(&self) -> String {
        "UartRx".to_string()
    }
}

impl Generator for UartRx {
    const NAME: &'static str = "UartRx";

    fn ports(&self) -> Vec<Port<'static>> {
        self.0.validate();
        UartRxIo::ports(self.0)
    }

    fn architecture(&self, c: &Circuit) {
        let p = self.0;
        p.validate();
        let io = UartRxIo::bind(c);
        let domain = c.domain(io.clock, !io.reset_n);
        let bit_period = p.bit_period();
        let half_period = bit_period / 2;
        let period_bits = u32::BITS - bit_period.leading_zeros();
        let period_const = const_uint(c, u64::from(bit_period), period_bits);
        let half_const = const_uint(c, u64::from(half_period), period_bits);
        let one_period = const_uint(c, 1, period_bits);
        let zero_period = c.uint(0, period_bits);
        let zero_bit = c.uint(0, 1);
        let one_bit = c.uint(1, 1);

        let counter = domain.reg_init("counter", zero_period);
        let sample_tick = counter.eq(zero_period);

        let sync0 = domain.reg_init("sync0", one_bit);
        let rxd_reg = domain.reg_init("rxd", one_bit);
        sync0.connect(io.rxd);
        rxd_reg.connect(sync0);

        let busy = domain.reg_init("busy", zero_bit);
        let shift = domain.reg_init("shift", c.uint(0, 8));
        let bit_reg = domain.reg_init("bit", c.uint(0, 4));
        let out_valid = domain.reg_init("outValid", zero_bit);
        let out_data = domain.reg_init("outData", c.uint(0, 8));

        c.when(!busy, || counter.connect(half_const)).otherwise(|| {
            c.when(!sample_tick, || {
                counter.connect(sub_wrap(counter, one_period, period_bits));
            })
            .otherwise(|| {
                counter.connect(bit_reg.eq(c.uint(9, 4)).mux(zero_period, period_const));
            });
        });

        c.when(busy & sample_tick, || {
            c.when(bit_reg.eq(c.uint(9, 4)), || busy.connect(zero_bit))
                .otherwise(|| {
                    c.when(bit_reg.eq(c.uint(0, 4)), || {
                        c.when(rxd_reg, || busy.connect(zero_bit));
                    })
                    .otherwise(|| {
                        shift.connect(rxd_reg.cat(shift.bits(7, 1)));
                    });
                });
        })
        .otherwise(|| {
            c.when(!busy & !rxd_reg, || {
                busy.connect(one_bit);
                shift.connect(c.uint(0, 8));
            });
        });

        c.when(!busy, || bit_reg.connect(c.uint(0, 4)))
            .otherwise(|| {
                c.when(busy & sample_tick, || {
                    bit_reg.connect(add_wrap(bit_reg, c.uint(1, 4), 4));
                });
            });

        c.when(out_valid, || out_valid.connect(zero_bit));
        c.when(
            busy & sample_tick & bit_reg.eq(c.uint(9, 4)) & rxd_reg,
            || {
                out_data.connect(shift);
                out_valid.connect(one_bit);
            },
        );

        io.data.connect(out_data);
        io.valid.connect(out_valid);
    }
}
