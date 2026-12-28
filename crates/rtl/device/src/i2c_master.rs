use nzea::{
    Circuit, Decoupled, Definition, Generator, Port,
    Type::{Bool, Clock},
    bundle, interface,
};
use rtl_common::arith::{add_wrap, ceil_log2, const_uint, mask, sub_wrap};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct I2cMasterParameter {
    pub width: u32,
    pub user_width: u32,
    pub id_width: u32,
    pub base: u64,
    pub clock_hz: u32,
    pub bit_hz: u32,
    pub slave_addr: u32,
}

impl I2cMasterParameter {
    pub fn new(
        width: u32,
        user_width: u32,
        id_width: u32,
        base: u64,
        clock_hz: u32,
        bit_hz: u32,
        slave_addr: u32,
    ) -> Self {
        let parameter = Self {
            width,
            user_width,
            id_width,
            base,
            clock_hz,
            bit_hz,
            slave_addr,
        };
        parameter.validate();
        parameter
    }

    #[track_caller]
    pub fn validate(&self) {
        assert_eq!(self.width, 32, "i2c master requires a 32-bit bus");
        assert!(self.user_width >= 1, "user_width must be >= 1");
        assert!(self.id_width >= 1, "id_width must be >= 1");
        assert!(
            self.base <= mask(self.width),
            "base does not fit the address width"
        );
        assert!(self.clock_hz > 0, "clock_hz must be positive");
        assert!(self.bit_hz > 0, "bit_hz must be positive");
        assert!(
            self.clock_hz / self.bit_hz >= 4,
            "a bit must carry both phases (need clock_hz / bit_hz >= 4)"
        );
        assert!(
            self.slave_addr < 128,
            "slave_addr must be a 7-bit address, got {}",
            self.slave_addr
        );
    }
}

bundle! {
    pub struct I2cPins() {
        scl: Bool,
        sda: Bool,
    }
}

interface! {
    pub struct I2cMasterIo(p: I2cMasterParameter) {
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        bus: Input(rtl_common::signals::lite_bus(p.width, p.user_width, p.id_width, true)),
        boundary: Output(I2cPins::ty()),
    }
}

pub struct I2cMaster(pub I2cMasterParameter);

impl I2cMaster {
    pub fn new(
        width: u32,
        user_width: u32,
        id_width: u32,
        base: u64,
        clock_hz: u32,
        bit_hz: u32,
        slave_addr: u32,
    ) -> Self {
        Self(I2cMasterParameter::new(
            width, user_width, id_width, base, clock_hz, bit_hz, slave_addr,
        ))
    }

    pub fn module_name(&self) -> String {
        format!(
            "I2cMaster_a{}_b{}_c{}_{}",
            self.0.slave_addr, self.0.bit_hz, self.0.clock_hz, self.0.base
        )
    }
}

impl Generator for I2cMaster {
    const NAME: &'static str = "I2cMaster";

    fn ports(&self) -> Vec<Port<'static>> {
        self.0.validate();
        I2cMasterIo::ports(self.0)
    }

    fn elaborate(&self) -> Circuit {
        let circuit = Circuit::with_ports(&self.module_name(), &self.ports());
        self.architecture(&circuit);
        circuit
    }

    fn define<'a>(&self, parent: &'a Circuit) -> Definition<'a> {
        let name = self.module_name();
        parent.define(&name, &self.ports(), |c| self.architecture(c))
    }

    fn architecture(&self, c: &Circuit) {
        let p = self.0;
        p.validate();
        let io = I2cMasterIo::bind(c);
        let req = Decoupled::bind(io.bus.field("req"));
        let resp = Decoupled::bind(io.bus.field("resp"));
        let domain = c.domain(io.clock, !io.reset_n);
        let width = p.width;
        let bit_period = p.clock_hz / p.bit_hz;
        let period_bits = ceil_log2(bit_period);
        let reload = const_uint(c, u64::from(bit_period - 1), period_bits);
        let half_period = const_uint(c, u64::from(bit_period / 2), period_bits);
        let zero_period = c.uint(0, period_bits);
        let one_period = const_uint(c, 1, period_bits);

        let zero_bit = c.uint(0, 1);
        let one_bit = c.uint(1, 1);
        let field_start = c.uint(0, 3);
        let field_addr = c.uint(1, 3);
        let field_pointer = c.uint(2, 3);
        let field_restart = c.uint(3, 3);
        let field_addr_read = c.uint(4, 3);
        let field_data = c.uint(5, 3);
        let field_stop = c.uint(6, 3);
        let bit_zero = c.uint(0, 4);
        let bit_one = c.uint(1, 4);
        let bit_eight = c.uint(8, 4);
        let byte_zero = c.uint(0, 2);
        let byte_one = c.uint(1, 2);
        let byte_three = c.uint(3, 2);
        let zero_byte = c.uint(0, 8);
        let zero_word = c.uint(0, width);

        let busy = domain.reg_init("busy", zero_bit);
        let is_read = domain.reg_init("isRead", zero_bit);
        let addr_reg = domain.reg_init("addrReg", zero_word);
        let wdata_reg = domain.reg_init("wdataReg", zero_word);
        let wstrb_reg = domain.reg_init("wstrbReg", c.uint(0, width / 8));
        let field = domain.reg_init("field", field_start);
        let bit_in_field = domain.reg_init("bitInField", bit_zero);
        let byte_in_data = domain.reg_init("byteInData", byte_zero);
        let counter = domain.reg_init("counter", reload);
        let tx_byte = domain.reg_init("txByte", zero_byte);
        let tx_word = domain.reg_init("txWord", zero_word);
        let read_word = domain.reg_init("readWord", zero_word);
        let resp_valid = domain.reg_init("respValid", zero_bit);
        let resp_data = domain.reg_init("respData", zero_word);
        let resp_user = domain.reg_init("respUser", c.uint(0, p.user_width));
        let resp_id = domain.reg_init("respId", c.uint(0, p.id_width));

        let tick = counter.eq(zero_period);
        let last_bit_of_field = bit_in_field.eq(bit_eight);
        let last_data_byte = byte_in_data.eq(byte_three);

        c.when(!busy, || {
            counter.connect(reload);
        })
        .otherwise(|| {
            c.when(tick, || {
                counter.connect(reload);
            })
            .otherwise(|| {
                counter.connect(sub_wrap(counter, one_period, period_bits));
            });
        });

        let local = sub_wrap(addr_reg, const_uint(c, p.base, width), width);
        let pointer_byte = local.bits(9, 2);
        let slave_word = p.slave_addr << 1;
        let addr_write = c.uint(u64::from(slave_word & 0xff), 8);
        let addr_read = c.uint(u64::from((slave_word | 1) & 0xff), 8);

        c.when(busy & tick & bit_in_field.lt(bit_eight), || {
            c.when(
                field.eq(field_addr) | field.eq(field_pointer) | field.eq(field_addr_read),
                || {
                    tx_byte.connect((tx_byte << 1).bits(7, 0));
                },
            )
            .otherwise(|| {
                c.when(field.eq(field_data), || {
                    tx_word.connect((tx_word << 1).bits(width - 1, 0));
                });
            });
        });

        c.when(busy & tick, || {
            let is_start = field.eq(field_start);
            let is_addr = field.eq(field_addr);
            let is_pointer = field.eq(field_pointer);
            let is_restart = field.eq(field_restart);
            let is_addr_read = field.eq(field_addr_read);
            let is_data = field.eq(field_data);
            c.when(is_start, || {
                field.connect(field_addr);
                bit_in_field.connect(bit_zero);
                tx_byte.connect(addr_write);
            })
            .elsewhen(is_addr, || {
                c.when(last_bit_of_field, || {
                    field.connect(field_pointer);
                    bit_in_field.connect(bit_zero);
                    tx_byte.connect(pointer_byte);
                })
                .otherwise(|| {
                    bit_in_field.connect(add_wrap(bit_in_field, bit_one, 4));
                });
            })
            .elsewhen(is_pointer, || {
                c.when(last_bit_of_field, || {
                    bit_in_field.connect(bit_zero);
                    c.when(is_read, || {
                        field.connect(field_restart);
                    })
                    .otherwise(|| {
                        field.connect(field_data);
                        byte_in_data.connect(byte_zero);
                        tx_word.connect(wdata_reg);
                    });
                })
                .otherwise(|| {
                    bit_in_field.connect(add_wrap(bit_in_field, bit_one, 4));
                });
            })
            .elsewhen(is_restart, || {
                field.connect(field_addr_read);
                bit_in_field.connect(bit_zero);
                tx_byte.connect(addr_read);
            })
            .elsewhen(is_addr_read, || {
                c.when(last_bit_of_field, || {
                    field.connect(field_data);
                    bit_in_field.connect(bit_zero);
                    byte_in_data.connect(byte_zero);
                    tx_word.connect(zero_word);
                    read_word.connect(zero_word);
                })
                .otherwise(|| {
                    bit_in_field.connect(add_wrap(bit_in_field, bit_one, 4));
                });
            })
            .elsewhen(is_data, || {
                c.when(last_bit_of_field, || {
                    bit_in_field.connect(bit_zero);
                    c.when(last_data_byte, || {
                        field.connect(field_stop);
                    })
                    .otherwise(|| {
                        byte_in_data.connect(add_wrap(byte_in_data, byte_one, 2));
                    });
                })
                .otherwise(|| {
                    bit_in_field.connect(add_wrap(bit_in_field, bit_one, 4));
                });
            })
            .otherwise(|| {
                busy.connect(zero_bit);
                resp_valid.connect(one_bit);
                resp_data.connect(is_read.mux(read_word, zero_word));
            });
        });

        c.when(resp_valid & resp.ready, || {
            resp_valid.connect(zero_bit);
        });

        let req_ready = (!busy) & (!resp_valid | resp.ready) & io.reset_n;
        req.ready.connect(req_ready);
        let fire = req.valid & req_ready;
        c.when(fire, || {
            addr_reg.connect(req.bits.field("addr"));
            wdata_reg.connect(req.bits.field("wdata"));
            wstrb_reg.connect(req.bits.field("wstrb"));
            resp_user.connect(req.bits.field("user"));
            resp_id.connect(req.bits.field("id"));
            is_read.connect(!req.bits.field("wen"));
            busy.connect(one_bit);
            field.connect(field_start);
            bit_in_field.connect(bit_zero);
            byte_in_data.connect(byte_zero);
        });

        resp.valid.connect(resp_valid);
        resp.bits.field("data").connect(resp_data);
        resp.bits.field("user").connect(resp_user);
        resp.bits.field("id").connect(resp_id);

        let scl_high = counter.lt(half_period);
        let ack_level = is_read.mux(last_data_byte.mux(one_bit, zero_bit), one_bit);
        let byte_level = last_bit_of_field.mux(one_bit, tx_byte.bit(7));
        let word_level = last_bit_of_field.mux(ack_level, tx_word.bit(31));
        let bit_level = field.eq(field_data).mux(word_level, byte_level);
        let start_or_restart = field.eq(field_start) | field.eq(field_restart);
        let stop_field = field.eq(field_stop);
        let special = start_or_restart | stop_field;
        let special_level = stop_field.mux(
            scl_high.mux(one_bit, zero_bit),
            scl_high.mux(zero_bit, one_bit),
        );
        let scl = (!busy) | special | scl_high;
        let sda = (!busy).mux(one_bit, special.mux(special_level, bit_level));
        io.boundary.field("scl").connect(scl);
        io.boundary.field("sda").connect(sda);
    }
}
