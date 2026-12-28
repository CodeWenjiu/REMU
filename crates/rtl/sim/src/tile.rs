use super::{
    Debugger, DebuggerIo, dpi_read_definition, dpi_read_instance, dpi_write_definition,
    dpi_write_instance,
};
use nzea::{
    Circuit, Definition, Generator, Port,
    Type::{Bool, Clock, UInt},
    Value,
};
use rtl_cache::CacheConfig;
use rtl_common::arith::ceil_log2;
use rtl_common::fabric::{AddressMap, LiteBus, connect_master_to_slave};
use rtl_core::CoreConfig;
use rtl_device::{BenchTimer, Clint, I2cMasterParameter, LocalRam, Uart};
use rtl_platform::*;
use rtl_tile::{TileFabric, assemble_fabric};

const TILE_USER: u32 = 6;
const TILE_ID: u32 = 1;

mod i2c;

nzea::interface! {
    struct DpiBusDeviceIo(w: u32) {
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        bus: Input(rtl_common::signals::dbus(w)),
    }
}

nzea::interface! {
    struct RamFabricSlaveIo(w: u32) {
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        bus: Input(rtl_common::signals::dbus(w)),
        boundary_clock: Input(Clock),
    }
}

nzea::interface! {
    struct FinisherBridgeIo(w: u32) {
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        bus: Input(rtl_common::signals::dbus(w)),
        boundary_finished: Output(Bool),
    }
}

nzea::interface! {
    struct PeripheralBridgeBridgeIo(w: u32) {
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        bus: Input(rtl_common::signals::dbus(w)),
    }
}

nzea::interface! {
    struct LiteBusDelayIo(w: u32) {
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        in_bus as "in": Input(rtl_common::signals::dbus(w)),
        out: Output(rtl_common::signals::dbus(w)),
    }
}

nzea::interface! {
    struct UartTxBridgeIo() {
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        txd: Input(Bool),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SimTile {
    pub core: CoreConfig,
    pub clock_hz: u32,
    pub icache: Option<CacheConfig>,
    pub dcache: Option<CacheConfig>,
    pub tcm: bool,
}

impl SimTile {
    pub fn new(
        core: CoreConfig,
        clock_hz: u32,
        icache: Option<CacheConfig>,
        dcache: Option<CacheConfig>,
        tcm: bool,
    ) -> Self {
        Self {
            core,
            clock_hz,
            icache,
            dcache,
            tcm,
        }
    }

    pub fn map(&self) -> AddressMap {
        rtl_tile::address_map(RAM_SIZE, true, self.tcm)
    }

    pub fn validate(&self) {
        assert!(
            (32..=64).contains(&self.core.width()),
            "tile width must be 32 or 64, got {}",
            self.core.width()
        );
    }
}

impl Generator for SimTile {
    const NAME: &'static str = "NzeaTile";

    fn ports(&self) -> Vec<Port<'static>> {
        self.validate();
        vec![Port::Input("clock", Clock), Port::Input("reset", Bool)]
    }

    fn architecture(&self, c: &Circuit) {
        let clock = c.signal("clock");
        let reset_n = !c.signal("reset");
        let width = self.core.width();
        let TileFabric { map, core, xbar } = assemble_fabric(
            c,
            self.map(),
            self.core,
            self.icache,
            self.dcache,
            clock,
            reset_n,
        );
        let user = map.user_width();
        let id = map.id_width();

        let bus_read = dpi_read_definition(c, "NzeaDpiBusRead", width);
        let i2c_read = (width == 32).then(|| i2c_read_definition(c, width));
        let bus_write = dpi_write_definition(c, width);

        let dpi_ports = DpiBusDeviceIo::ports(width);
        let dpi_def = c.define("BusDpiDevice", &dpi_ports, |child| {
            let io = DpiBusDeviceIo::bind(child);
            let domain = child.domain(io.clock, !io.reset_n);
            let resp_valid = domain.reg_init("respValid", child.uint(0, 1));
            let resp_data = domain.reg("respData", UInt(width));
            let resp_user = domain.reg("respUser", UInt(TILE_USER));
            let resp_id = domain.reg("respId", UInt(TILE_ID));
            let bus = LiteBus::bind(io.bus);
            let advance = !resp_valid | bus.resp.ready;
            let ready = (!resp_valid | advance) & io.reset_n;
            bus.req.ready.connect(ready);
            let fire = bus.req.valid & ready;
            let is_read = !bus.wen();
            let rdata = dpi_read_instance(child, &bus_read, fire & is_read, bus.addr());
            dpi_write_instance(
                child,
                &bus_write,
                io.clock,
                fire & bus.wen(),
                bus.addr(),
                bus.wdata(),
                bus.wstrb().pad(32),
            );
            child
                .when(fire, || {
                    resp_valid.connect(child.uint(1, 1));
                    resp_data.connect(is_read.mux(rdata, child.uint(0, width)));
                    resp_user.connect(bus.req_user());
                    resp_id.connect(bus.req_id());
                })
                .otherwise(|| {
                    child.when(resp_valid & advance, || {
                        resp_valid.connect(child.uint(0, 1));
                    });
                });
            bus.resp.valid.connect(resp_valid);
            bus.resp_data().connect(resp_data);
            bus.resp_user().connect(resp_user);
            bus.resp_id().connect(resp_id);
        });

        let ram_latency = delay_at(MEMORY_HZ, MEMORY_CYCLES, self.clock_hz);
        let display_latency = delay_at(
            PERIPHERAL_DEVICE_HZ,
            PERIPHERAL_DEVICE_CYCLES,
            self.clock_hz,
        );
        let ram_delay = define_delay(c, width, ram_latency);
        let display_delay = if display_latency == ram_latency {
            None
        } else {
            Some(define_delay(c, width, display_latency))
        };

        let ram_ports = RamFabricSlaveIo::ports(width);
        let ram_def = c.define("RamFabricSlave", &ram_ports, |child| {
            let io = RamFabricSlaveIo::bind(child);
            dpi_slave_wrapper(
                child,
                io.clock,
                io.reset_n,
                io.bus,
                Some(&ram_delay),
                &dpi_def,
            );
        });

        let finisher_ports = FinisherBridgeIo::ports(width);
        let finisher_def = c.define("SifiveTestFinisher", &finisher_ports, |child| {
            let io = FinisherBridgeIo::bind(child);
            io.boundary_finished.connect(child.uint(0, 1));
            dpi_slave_wrapper(child, io.clock, io.reset_n, io.bus, None, &dpi_def);
        });

        let display_ports = PeripheralBridgeBridgeIo::ports(width);
        let display_def = c.define("PeripheralBridge", &display_ports, |child| {
            let io = PeripheralBridgeBridgeIo::bind(child);
            let delay = display_delay.as_ref().unwrap_or(&ram_delay);
            dpi_slave_wrapper(child, io.clock, io.reset_n, io.bus, Some(delay), &dpi_def);
        });

        let uart_tx = (width == 32).then(|| {
            let ports = UartTxBridgeIo::ports();
            c.define("UartTxBridge", &ports, |child| {
                uart_tx_bridge(child, width, self.clock_hz, &bus_write);
            })
        });

        let debugger = DebuggerIo::instance(&c.instance("debugger", &Debugger(width).define(c)));
        debugger.clock.connect(clock);
        debugger.reset_n.connect(reset_n);
        debugger.trace.connect(core.commit_msg);
        debugger.trap.connect(core.trap_report);

        for port in &map.slaves {
            let name = port.name.as_str();
            let bus = xbar.output(&map, name);
            match name {
                "ram" => {
                    let dev = c.instance("ram", &ram_def);
                    dev.signal("clock").connect(clock);
                    dev.signal("resetN").connect(reset_n);
                    dev.signal("boundary_clock").connect(clock);
                    connect_master_to_slave(bus, dev.signal("bus"), true);
                }
                "uart16550" if width == 32 => {
                    let def = Uart::new(width, user, id, self.clock_hz, LINE_HZ).define(c);
                    let dev = c.instance("uart16550", &def);
                    dev.signal("clock").connect(clock);
                    dev.signal("resetN").connect(reset_n);
                    connect_master_to_slave(bus, dev.signal("bus"), true);
                    let monitor = c.instance("uartTxBridge", uart_tx.as_ref().unwrap());
                    monitor.signal("clock").connect(clock);
                    monitor.signal("resetN").connect(reset_n);
                    monitor
                        .signal("txd")
                        .connect(dev.signal("boundary").field("txd"));
                }
                "uart16550" => connect_dpi_device(c, "uart16550", &dpi_def, clock, reset_n, bus),
                "finisher" => {
                    let dev = c.instance("finisher", &finisher_def);
                    dev.signal("clock").connect(clock);
                    dev.signal("resetN").connect(reset_n);
                    connect_master_to_slave(bus, dev.signal("bus"), true);
                }
                "bench_timer" => {
                    let def =
                        BenchTimer::new(width, user, id, port.range.base(), port.range.size())
                            .define(c);
                    let dev = c.instance(name, &def);
                    dev.signal("clock").connect(clock);
                    dev.signal("resetN").connect(reset_n);
                    connect_master_to_slave(bus, dev.signal("bus"), true);
                }
                "clint" => {
                    let def =
                        Clint::new(width, user, id, port.range.base(), self.clock_hz, TIME_HZ)
                            .define(c);
                    let dev = c.instance(name, &def);
                    dev.signal("clock").connect(clock);
                    dev.signal("resetN").connect(reset_n);
                    dev.signal("timeResetN").connect(c.uint(1, 1));
                    connect_master_to_slave(bus, dev.signal("bus"), true);
                    let interrupt = dev.signal("boundary").field("timer_interrupt");
                    let irq = interrupt.mux(c.uint(1 << 7, 32), c.uint(0, 32));
                    core.irq.connect(irq);
                    debugger.irq.connect(irq);
                }
                "display" => {
                    let dev = c.instance("display", &display_def);
                    dev.signal("clock").connect(clock);
                    dev.signal("resetN").connect(reset_n);
                    connect_master_to_slave(bus, dev.signal("bus"), true);
                }
                "arm" | "scan" | "motion" if width == 32 => {
                    let slave_addr = match name {
                        "arm" => ARM_SLAVE_ADDR,
                        "scan" => SCAN_SLAVE_ADDR,
                        "motion" => MOTION_SLAVE_ADDR,
                        _ => unreachable!(),
                    };
                    let parameter = I2cMasterParameter::new(
                        width,
                        user,
                        id,
                        port.range.base(),
                        self.clock_hz,
                        I2C_HZ,
                        slave_addr,
                    );
                    let def =
                        i2c::define(c, name, parameter, i2c_read.as_ref().unwrap(), &bus_write);
                    let dev = c.instance(name, &def);
                    dev.signal("clock").connect(clock);
                    dev.signal("resetN").connect(reset_n);
                    connect_master_to_slave(bus, dev.signal("bus"), true);
                }
                "arm" | "scan" | "motion" => {
                    connect_dpi_device(c, name, &dpi_def, clock, reset_n, bus)
                }
                "itcm" | "dtcm" => {
                    let def = LocalRam::new(width, user, id, port.range.size() as u32).define(c);
                    let dev = c.instance(name, &def);
                    dev.signal("clock").connect(clock);
                    dev.signal("resetN").connect(reset_n);
                    connect_master_to_slave(bus, dev.signal("bus"), true);
                }
                _ => unreachable!("unmapped tile window '{name}'"),
            }
        }
    }
}

fn i2c_read_definition<'a>(c: &'a Circuit, width: u32) -> Definition<'a> {
    let ports = [
        Port::Input("clock", Clock),
        Port::Input("enable", Bool),
        Port::Input("addr", UInt(width)),
        Port::Output("rdata", UInt(width)),
    ];
    c.ext_module("NzeaDpiI2cRead", "NzeaDpiI2cRead", &ports, &[])
}

fn delay_at(hz: u32, cycles: u32, bus_hz: u32) -> u32 {
    let scaled = u64::from(cycles) * u64::from(bus_hz);
    let latency = (scaled + u64::from(hz) - 1) / u64::from(hz);
    u32::try_from(latency.max(1)).expect("bridge latency exceeds u32")
}

fn define_delay<'a>(c: &'a Circuit, width: u32, latency: u32) -> Definition<'a> {
    let ports = LiteBusDelayIo::ports(width);
    let name = format!("LiteBusDelay_latency{latency}");
    c.define(&name, &ports, |child| {
        let io = LiteBusDelayIo::bind(child);
        let domain = child.domain(io.clock, !io.reset_n);
        let in_bus = LiteBus::bind(io.in_bus);
        let out_bus = LiteBus::bind(io.out);
        out_bus.req.valid.connect(in_bus.req.valid);
        out_bus.req.bits.connect(in_bus.req.bits);
        in_bus.req.ready.connect(out_bus.req.ready);

        let stages = (latency - 1) as usize;
        let stage_valid: Vec<Value<'_>> = (0..stages)
            .map(|index| domain.reg_init(&format!("stageValid{index}"), child.uint(0, 1)))
            .collect();
        let stage_data: Vec<Value<'_>> = (0..stages)
            .map(|index| domain.reg(&format!("stageData{index}"), UInt(width)))
            .collect();
        let stage_user: Vec<Value<'_>> = (0..stages)
            .map(|index| domain.reg(&format!("stageUser{index}"), UInt(TILE_USER)))
            .collect();
        let stage_id: Vec<Value<'_>> = (0..stages)
            .map(|index| domain.reg(&format!("stageId{index}"), UInt(TILE_ID)))
            .collect();

        let (out_valid, out_data, out_user, out_id) = if stages == 0 {
            (
                out_bus.resp.valid,
                out_bus.resp.bits.field("data"),
                out_bus.resp.bits.field("user"),
                out_bus.resp.bits.field("id"),
            )
        } else {
            let last = stages - 1;
            (
                stage_valid[last],
                stage_data[last],
                stage_user[last],
                stage_id[last],
            )
        };
        let advance = !out_valid | in_bus.resp.ready;
        out_bus.resp.ready.connect(advance);
        let take = out_bus.resp.valid & advance;
        in_bus.resp.valid.connect(out_valid);
        in_bus.resp.bits.field("data").connect(out_data);
        in_bus.resp.bits.field("user").connect(out_user);
        in_bus.resp.bits.field("id").connect(out_id);

        if stages > 0 {
            child.when(advance, || {
                for index in 1..stages {
                    stage_valid[index].connect(stage_valid[index - 1]);
                    stage_data[index].connect(stage_data[index - 1]);
                    stage_user[index].connect(stage_user[index - 1]);
                    stage_id[index].connect(stage_id[index - 1]);
                }
                stage_valid[0].connect(take);
                child.when(take, || {
                    stage_data[0].connect(out_bus.resp.bits.field("data"));
                    stage_user[0].connect(out_bus.resp.bits.field("user"));
                    stage_id[0].connect(out_bus.resp.bits.field("id"));
                });
            });
        }
    })
}

fn dpi_slave_wrapper<'a>(
    c: &'a Circuit,
    clock: Value<'a>,
    reset_n: Value<'a>,
    bus: Value<'a>,
    delay: Option<&Definition<'_>>,
    dpi_def: &Definition<'_>,
) {
    let dpi_bus = if let Some(delay_def) = delay {
        let delay = c.instance("delay", delay_def);
        delay.signal("clock").connect(clock);
        delay.signal("resetN").connect(reset_n);
        connect_master_to_slave(bus, delay.signal("in"), true);
        delay.signal("out")
    } else {
        bus
    };
    let dpi = c.instance("dpi", dpi_def);
    dpi.signal("clock").connect(clock);
    dpi.signal("resetN").connect(reset_n);
    connect_master_to_slave(dpi_bus, dpi.signal("bus"), true);
}

fn connect_dpi_device<'a>(
    c: &'a Circuit,
    name: &str,
    dpi_def: &Definition<'_>,
    clock: Value<'a>,
    reset_n: Value<'a>,
    bus: LiteBus<'a>,
) {
    let dev = c.instance(name, dpi_def);
    dev.signal("clock").connect(clock);
    dev.signal("resetN").connect(reset_n);
    connect_master_to_slave(bus, dev.signal("bus"), true);
}

fn uart_tx_bridge(c: &Circuit, width: u32, clock_hz: u32, write_def: &Definition<'_>) {
    let io = UartTxBridgeIo::bind(c);
    let domain = c.domain(io.clock, !io.reset_n);
    let bit_period = clock_hz / LINE_HZ;
    assert!(
        bit_period >= 4,
        "UART bit period of {bit_period} cycles is too short to decode"
    );
    let bit_ticks = bit_period + 1;
    let sample_delay = bit_period + bit_ticks / 2;
    let timer_width = ceil_log2(sample_delay + 1).max(1);
    let state = domain.reg_init("state", c.uint(0, 2));
    let timer = domain.reg_init("timer", c.uint(0, timer_width));
    let bit_index = domain.reg_init("bitIndex", c.uint(0, 4));
    let data = domain.reg_init("data", c.uint(0, 8));
    let zero_timer = c.uint(0, timer_width);
    let one_timer = c.uint(1, timer_width);
    let state_idle = c.uint(0, 2);
    let state_data = c.uint(1, 2);
    let state_stop = c.uint(2, 2);

    c.when(state.eq(state_idle), || {
        c.when(!io.txd, || {
            state.connect(state_data);
            bit_index.connect(c.uint(0, 4));
            timer.connect(c.uint(u64::from(sample_delay), timer_width));
            data.connect(c.uint(0, 8));
        });
    })
    .elsewhen(state.eq(state_data), || {
        c.when(timer.eq(zero_timer), || {
            c.when(bit_index.lt(c.uint(8, 4)), || {
                data.connect(io.txd.cat(data.bits(7, 1)));
                bit_index.connect((bit_index + c.uint(1, 4)).bits(3, 0));
                timer.connect(c.uint(u64::from(bit_ticks - 1), timer_width));
            })
            .otherwise(|| {
                state.connect(state_stop);
                timer.connect(c.uint(u64::from(bit_ticks / 2 - 1), timer_width));
            });
        })
        .otherwise(|| {
            timer.connect((timer - one_timer).bits(timer_width - 1, 0));
        });
    })
    .otherwise(|| {
        c.when(timer.eq(zero_timer), || {
            state.connect(state_idle);
        })
        .otherwise(|| {
            timer.connect((timer - one_timer).bits(timer_width - 1, 0));
        });
    });

    let write_enable = state.eq(state_stop) & timer.eq(zero_timer);
    dpi_write_instance(
        c,
        write_def,
        io.clock,
        write_enable,
        c.uint(UART_BASE, width),
        data.pad(width),
        c.uint(1, 32),
    );
}
