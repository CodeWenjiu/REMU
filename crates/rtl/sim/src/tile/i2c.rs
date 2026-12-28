use crate::dpi_write_instance;
use nzea::{Circuit, Decoupled, Definition, Type::Bool, Value};
use rtl_device::{I2cMasterIo, I2cMasterParameter};

pub(super) fn define<'a>(
    c: &'a Circuit,
    scope: &str,
    parameter: I2cMasterParameter,
    read_def: &Definition<'_>,
    write_def: &Definition<'_>,
) -> Definition<'a> {
    let name = format!(
        "I2cMaster_{}_a{}_b{}_c{}_{}",
        scope, parameter.slave_addr, parameter.bit_hz, parameter.clock_hz, parameter.base
    );
    let ports = I2cMasterIo::ports(parameter);
    c.define(&name, &ports, |child| {
        architecture(child, scope, parameter, read_def, write_def);
    })
}

fn architecture(
    c: &Circuit,
    scope: &str,
    parameter: I2cMasterParameter,
    read_def: &Definition<'_>,
    write_def: &Definition<'_>,
) {
    let io = I2cMasterIo::bind(c);
    let domain = c.domain(io.clock, !io.reset_n);
    let req = Decoupled::bind(io.bus.field("req"));
    let resp = Decoupled::bind(io.bus.field("resp"));

    let bit_period = parameter.clock_hz / parameter.bit_hz;
    let period_bits = rtl_common::arith::ceil_log2(bit_period);
    let reload = c.uint(u64::from(bit_period - 1), period_bits);
    let half_period = c.uint(u64::from(bit_period / 2), period_bits);

    let busy = domain.reg_init("busy", c.uint(0, 1));
    let is_read = domain.reg_init("isRead", c.uint(0, 1));
    let addr_reg = domain.reg_init("addrReg", c.uint(0, parameter.width));
    let wdata_reg = domain.reg_init("wdataReg", c.uint(0, parameter.width));
    let wstrb_reg = domain.reg_init("wstrbReg", c.uint(0, parameter.width / 8));
    let field = domain.reg_init("field", c.uint(0, 3));
    let bit_in_field = domain.reg_init("bitInField", c.uint(0, 4));
    let byte_in_data = domain.reg_init("byteInData", c.uint(0, 2));
    let counter = domain.reg_init("counter", reload);
    let tx_byte = domain.reg_init("txByte", c.uint(0, 8));
    let tx_word = domain.reg_init("txWord", c.uint(0, parameter.width));
    let read_word = domain.reg_init("readWord", c.uint(0, parameter.width));
    let resp_valid = domain.reg_init("respValid", c.uint(0, 1));
    let resp_data = domain.reg_init("respData", c.uint(0, parameter.width));
    let resp_user = domain.reg_init("respUser", c.uint(0, parameter.user_width));
    let resp_id = domain.reg_init("respId", c.uint(0, parameter.id_width));

    let zero_bit = c.uint(0, 1);
    let one_bit = c.uint(1, 1);
    let zero_period = c.uint(0, period_bits);
    let one_period = c.uint(1, period_bits);
    let bit_zero = c.uint(0, 4);
    let bit_eight = c.uint(8, 4);
    let byte_zero = c.uint(0, 2);
    let byte_three = c.uint(3, 2);
    let zero_word = c.uint(0, parameter.width);
    let field_start = c.uint(0, 3);
    let field_addr = c.uint(1, 3);
    let field_pointer = c.uint(2, 3);
    let field_restart = c.uint(3, 3);
    let field_addr_read = c.uint(4, 3);
    let field_data = c.uint(5, 3);
    let field_stop = c.uint(6, 3);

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
            counter.connect((counter - one_period).bits(period_bits - 1, 0));
        });
    });

    let local = (addr_reg - c.uint(parameter.base, parameter.width)).bits(parameter.width - 1, 0);
    let pointer_byte = local.bits(9, 2);
    let slave_word = parameter.slave_addr << 1;
    let addr_write = c.uint(u64::from(slave_word & 0xff), 8);
    let addr_read = c.uint(u64::from((slave_word | 1) & 0xff), 8);

    let read_enable = busy & field.eq(field_addr_read) & last_bit_of_field & counter.eq(one_period);
    let far_read = dpi_read_instance(c, read_def, io.clock, read_enable, addr_reg);
    let frame_end =
        busy & field.eq(field_data) & last_bit_of_field & last_data_byte & tick & !is_read;
    dpi_write_instance(
        c,
        write_def,
        io.clock,
        frame_end,
        addr_reg,
        wdata_reg,
        wstrb_reg.pad(32),
    );

    c.when(busy & tick & bit_in_field.lt(bit_eight), || {
        c.when(
            field.eq(field_addr) | field.eq(field_pointer) | field.eq(field_addr_read),
            || {
                tx_byte.connect((tx_byte << 1).bits(7, 0));
            },
        )
        .otherwise(|| {
            c.when(field.eq(field_data), || {
                tx_word.connect((tx_word << 1).bits(parameter.width - 1, 0));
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
                bit_in_field.connect((bit_in_field + c.uint(1, 4)).bits(3, 0));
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
                bit_in_field.connect((bit_in_field + c.uint(1, 4)).bits(3, 0));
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
                tx_word.connect(far_read);
                read_word.connect(far_read);
            })
            .otherwise(|| {
                bit_in_field.connect((bit_in_field + c.uint(1, 4)).bits(3, 0));
            });
        })
        .elsewhen(is_data, || {
            c.when(last_bit_of_field, || {
                bit_in_field.connect(bit_zero);
                c.when(last_data_byte, || {
                    field.connect(field_stop);
                })
                .otherwise(|| {
                    byte_in_data.connect((byte_in_data + c.uint(1, 2)).bits(1, 0));
                });
            })
            .otherwise(|| {
                bit_in_field.connect((bit_in_field + c.uint(1, 4)).bits(3, 0));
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
    let fire = c.wire("fire", Bool);
    fire.connect(req.valid & req_ready);
    if rtl_common::stat::active() {
        let stats = rtl_common::stat::StatScope::root().child(scope);
        let region = rtl_common::stat::StatRegion::new("bus", "Off-chip bus residency");
        for (name, event, doc) in [
            ("frames", fire, "frames started (one access each)"),
            ("busy", busy, "cycles the wire is held by a frame"),
        ] {
            stats
                .stat(c, io.clock, io.reset_n, name, &region, doc)
                .inc(event);
        }
    }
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

fn dpi_read_instance<'a>(
    c: &'a Circuit,
    definition: &Definition<'_>,
    clock: Value<'a>,
    enable: Value<'a>,
    addr: Value<'a>,
) -> Value<'a> {
    let instance = c.instance("dpiRead", definition);
    instance.signal("clock").connect(clock);
    instance.signal("enable").connect(enable);
    instance.signal("addr").connect(addr);
    instance.signal("rdata")
}
