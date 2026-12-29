use nzea::{
    Circuit, Generator,
    Type::{Bool, Clock, UInt},
    bundle, interface, when,
};
use rtl_common::arith::{add_wrap, const_uint, sub_wrap};
use rtl_common::fabric::{LiteBus, LiteBusShape};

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
        #[clock]
        clock: Input(Clock),
        #[reset(active_low)]
        reset_n: Input(Bool),
        bus: Input(LiteBus(LiteBusShape::new(p.width, p.user_width, p.id_width, true))),
        boundary: Output(UartPins()),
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
    type Io<'a> = UartIo<'a>;

    fn parameters(&self) -> UartParameter {
        self.0
    }

    fn validate_parameters(&self) {
        self.0.validate();
    }

    #[nzea::named]
    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let p = self.0;
        let domain = c.current_domain();
        let width = p.width;
        let bit_period = p.bit_period();
        let period_bits = u32::BITS - bit_period.leading_zeros();
        let period_const = const_uint(c, u64::from(bit_period), period_bits);
        let one_period = const_uint(c, 1, period_bits);
        let zero_period = c.uint(0, period_bits);
        let zero_bit = c.uint(0, 1);
        let one_bit = c.uint(1, 1);
        let zero_byte = c.uint(0, 8);

        let dlab = domain.reg_init(zero_bit);
        let divisor_low = domain.reg_init(zero_byte);
        let divisor_high = domain.reg_init(zero_byte);
        let interrupt_enable = domain.reg_init(zero_byte);
        let line_control = domain.reg_init(c.uint(3, 8));
        let modem_control = domain.reg_init(zero_byte);
        let transmit = domain.reg_init(zero_byte);
        let pending = domain.reg_init(zero_bit);

        let shift = domain.reg_init(c.uint(0, 10));
        let bit_reg = domain.reg_init(c.uint(0, 4));
        let counter = domain.reg_init(zero_period);
        let busy = domain.reg_init(zero_bit);
        let tick = counter.eq(zero_period);

        when! {
            !busy => counter.connect(period_const),
            !tick => counter.connect(sub_wrap(counter, one_period, period_bits)),
            _ => counter.connect(period_const),
        }

        when!(pending & !busy => pending.connect(zero_bit));

        when! {
            busy & tick => {
                when! {
                    bit_reg.eq_uint(9) => busy.connect(zero_bit),
                    _ => shift.connect(zero_bit.cat(shift.bits(9, 1))),
                }
            }
            !busy & pending => {
                busy.connect(one_bit);
                shift.connect(one_bit.cat(transmit).cat(zero_bit));
            }
        }

        when! {
            !busy => bit_reg.connect(c.uint(0, 4)),
            busy & tick => bit_reg.connect(add_wrap(bit_reg, c.uint(1, 4), 4)),
        }

        let data_bit = shift.bit(0).eq(one_bit);
        let running_bit = bit_reg.eq_uint(9).mux(one_bit, data_bit);
        let framed_bit = bit_reg.eq_uint(0).mux(zero_bit, running_bit);
        let txd = (!busy).mux(one_bit, framed_bit);
        io.boundary.txd.connect(txd);

        let status = (!pending & !busy).cat(!pending).cat(c.uint(0, 6));
        let zero8 = c.uint(0, 8);
        let read_low = line_control.cat(zero8).cat(interrupt_enable).cat(zero8);
        let read_high = zero8.cat(zero8).cat(status).cat(modem_control);

        let bus_cycle = domain.reg_init(c.uint(0, 2));
        let resp_user = domain.reg_init(c.uint(0, p.user_width));
        let resp_id = domain.reg_init(c.uint(0, p.id_width));
        let resp_data = domain.reg_init(c.uint(0, width));

        let LiteBus { req, resp } = *io.bus;
        let local = req.bits.addr;
        let word = local.bits(3, 2);
        let word_lo = word.eq_uint(0);
        let wdata = req.bits.wdata();
        let strobe = req.bits.wstrb();
        let data_byte0 = wdata.bits(7, 0);
        let data_byte1 = wdata.bits(15, 8);
        let data_byte3 = wdata.bits(31, 24);
        let strobe_byte0 = strobe.bit(0).eq(one_bit);
        let strobe_byte1 = strobe.bit(1).eq(one_bit);
        let strobe_byte3 = strobe.bit(3).eq(one_bit);
        let dlab_bit = wdata.bit(31).eq(one_bit);
        let read_data = word_lo.mux(read_low, read_high);

        let thr_write = req.bits.wen() & word_lo & !dlab & strobe_byte0;
        let req_ready = bus_cycle.eq_uint(0) & !(thr_write & pending);
        let req_fire = req.valid & req_ready;

        req.ready.connect(req_ready);
        resp.valid.connect(bus_cycle.eq_uint(3));
        resp.bits.data.connect(resp_data);
        resp.bits.user.connect(resp_user);
        resp.bits.id.connect(resp_id);

        when!(req_fire => {
            resp_user.connect(req.bits.user);
            resp_id.connect(req.bits.id);
            resp_data.connect(read_data);
            when!(req.bits.wen() => {
                when! {
                    word_lo => {
                        when!(strobe_byte0 => {
                            when! {
                                dlab => divisor_low.connect(data_byte0),
                                _ => {
                                    transmit.connect(data_byte0);
                                    pending.connect(one_bit);
                                }
                            }
                        });
                        when!(strobe_byte1 => {
                            when! {
                                dlab => divisor_high.connect(data_byte1),
                                _ => interrupt_enable.connect(data_byte1),
                            }
                        });
                        when!(strobe_byte3 => {
                            line_control.connect(data_byte3);
                            dlab.connect(dlab_bit);
                        });
                    }
                    strobe_byte0 => modem_control.connect(data_byte0),
                }
            });
            bus_cycle.connect(c.uint(1, 2));
        });
        when!(bus_cycle.eq_uint(1) => bus_cycle.connect(c.uint(2, 2)));
        when!(bus_cycle.eq_uint(2) => bus_cycle.connect(c.uint(3, 2)));
        when!(bus_cycle.eq_uint(3) & resp.ready => bus_cycle.connect(c.uint(0, 2)));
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
    pub struct UartRxIo(_p: UartRxParameter) {
        clock: Input(Clock),
        reset_n: Input(Bool),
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
    type Io<'a> = UartRxIo<'a>;

    fn parameters(&self) -> UartRxParameter {
        self.0
    }

    fn validate_parameters(&self) {
        self.0.validate();
    }

    #[nzea::named]
    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let p = self.0;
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

        let counter = domain.reg_init(zero_period);
        let sample_tick = counter.eq(zero_period);

        let sync0 = domain.reg_init(one_bit);
        let rxd_reg = domain.reg_init(one_bit);
        sync0.connect(io.rxd);
        rxd_reg.connect(sync0);

        let busy = domain.reg_init(zero_bit);
        let shift = domain.reg_init(c.uint(0, 8));
        let bit_reg = domain.reg_init(c.uint(0, 4));
        let out_valid = domain.reg_init(zero_bit);
        let out_data = domain.reg_init(c.uint(0, 8));

        when! {
            !busy => counter.connect(half_const),
            !sample_tick => counter.connect(sub_wrap(counter, one_period, period_bits)),
            _ => counter.connect(bit_reg.eq_uint(9).mux(zero_period, period_const)),
        }

        when! {
            busy & sample_tick => {
                when! {
                    bit_reg.eq_uint(9) => busy.connect(zero_bit),
                    bit_reg.eq_uint(0) => {
                        when!(rxd_reg => busy.connect(zero_bit));
                    }
                    _ => shift.connect(rxd_reg.cat(shift.bits(7, 1))),
                }
            }
            !busy & !rxd_reg => {
                busy.connect(one_bit);
                shift.connect(c.uint(0, 8));
            }
        }

        when! {
            !busy => bit_reg.connect(c.uint(0, 4)),
            busy & sample_tick => bit_reg.connect(add_wrap(bit_reg, c.uint(1, 4), 4)),
        }

        when!(out_valid => out_valid.connect(zero_bit));
        when!(busy & sample_tick & bit_reg.eq_uint(9) & rxd_reg => {
            out_data.connect(shift);
            out_valid.connect(one_bit);
        });

        io.data.connect(out_data);
        io.valid.connect(out_valid);
    }
}
