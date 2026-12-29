use super::{
    Debugger, LiteBusDelay, LiteBusDelayIo, bus, dpi_read_definition, dpi_write_definition,
    dpi_write_instance,
};
use nzea::{
    Circuit, Definition, Generator, Interface,
    Type::{Bool, Clock, UInt},
    link, when,
};
use rtl_cache::CacheConfig;
use rtl_common::arith::ceil_log2;
use rtl_common::fabric::{AddressMap, LiteBus, LiteBusPort, LiteBusShape};
use rtl_core::CoreConfig;
use rtl_device::{BenchTimer, Clint, I2cMasterIo, I2cMasterParameter, Uart};
use rtl_platform::*;
use rtl_tile::{TileFabric, assemble_fabric};

mod i2c;

nzea::interface! {
    struct BusIo(w: u32) {
        #[clock]
        clock: Input(Clock),
        #[reset(active_low)]
        reset_n: Input(Bool),
        bus: Input(LiteBus(LiteBusShape::dbus(w))),
    }
}

nzea::interface! {
    struct RamFabricSlaveIo(w: u32) {
        #[clock]
        clock: Input(Clock),
        #[reset(active_low)]
        reset_n: Input(Bool),
        bus: Input(LiteBus(LiteBusShape::dbus(w))),
        boundary_clock: Input(Clock),
    }
}

nzea::interface! {
    struct FinisherBridgeIo(w: u32) {
        #[clock]
        clock: Input(Clock),
        #[reset(active_low)]
        reset_n: Input(Bool),
        bus: Input(LiteBus(LiteBusShape::dbus(w))),
        boundary_finished: Output(Bool),
    }
}

nzea::interface! {
    struct UartTxBridgeIo() {
        #[clock]
        clock: Input(Clock),
        #[reset(active_low)]
        reset_n: Input(Bool),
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

nzea::interface! {
    pub struct SimTileIo() {
        #[clock]
        clock: Input(Clock),
        #[reset(active_high)]
        reset: Input(Bool),
    }
}

impl Generator for SimTile {
    const NAME: &'static str = "NzeaTile";
    type Io<'a> = SimTileIo<'a>;

    fn parameters(&self) {}

    fn validate_parameters(&self) {
        self.validate();
    }

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let width = self.core.width();
        let TileFabric { map, core, xbar } =
            assemble_fabric(c, self.map(), self.core, self.icache, self.dcache);
        let user = map.user_width();
        let id = map.id_width();

        let bus_read = dpi_read_definition(c, "NzeaDpiBusRead", width);
        let i2c_read = (width == 32).then(|| i2c_read_definition(c, width));
        let bus_write = dpi_write_definition(c, width);

        let dpi_def = c.define("BusDpiDevice", &BusIo::ports(width), |child| {
            let (io, _domain) = BusIo::bind_in_domain(child);
            bus::respond(io.bus, &bus_read, Some(&bus_write));
        });

        let ram_latency = delay_at(MEMORY_HZ, MEMORY_CYCLES, self.clock_hz);
        let display_latency = delay_at(
            PERIPHERAL_DEVICE_HZ,
            PERIPHERAL_DEVICE_CYCLES,
            self.clock_hz,
        );
        let delay = |latency| {
            LiteBusDelay {
                shape: LiteBusShape::dbus(width),
                latency,
            }
            .define(c)
        };
        let ram_delay = delay(ram_latency);
        let display_delay = (display_latency != ram_latency).then(|| delay(display_latency));

        let ram_def = c.define("RamFabricSlave", &RamFabricSlaveIo::ports(width), |child| {
            let (io, _domain) = RamFabricSlaveIo::bind_in_domain(child);
            dpi_slave_wrapper(child, io.bus, Some(&ram_delay), &dpi_def);
        });
        let finisher_def = c.define(
            "SifiveTestFinisher",
            &FinisherBridgeIo::ports(width),
            |child| {
                let (io, _domain) = FinisherBridgeIo::bind_in_domain(child);
                io.boundary_finished.connect(child.uint(0, 1));
                dpi_slave_wrapper(child, io.bus, None, &dpi_def);
            },
        );
        let display_def = c.define("PeripheralBridge", &BusIo::ports(width), |child| {
            let (io, _domain) = BusIo::bind_in_domain(child);
            let delay = display_delay.as_ref().unwrap_or(&ram_delay);
            dpi_slave_wrapper(child, io.bus, Some(delay), &dpi_def);
        });

        let uart_tx = (width == 32).then(|| {
            let ports = UartTxBridgeIo::ports();
            c.define("UartTxBridge", &ports, |child| {
                uart_tx_bridge(child, width, self.clock_hz, &bus_write);
            })
        });

        let debugger = Debugger(width).instantiate(c);
        let ram = RamFabricSlaveIo::instantiate_named(c, "ram", &ram_def);
        link! {
            debugger.trace := core.commit_msg;
            debugger.trap := core.trap_report;
            ram.boundary_clock := io.clock;
            ram.bus := xbar.ram;
        }

        if let Some(tx) = uart_tx {
            let uart = Uart::new(width, user, id, self.clock_hz, LINE_HZ)
                .instantiate_named(c, "uart16550");
            let monitor = UartTxBridgeIo::instantiate_named(c, "uartTxBridge", &tx);
            link! {
                uart.bus := xbar.uart;
                monitor.txd := uart.boundary.txd;
            }
        } else {
            let uart = BusIo::instantiate_named(c, "uart16550", &dpi_def);
            link!(uart.bus := xbar.uart);
        }

        let finisher = FinisherBridgeIo::instantiate_named(c, "finisher", &finisher_def);
        let timer = BenchTimer::new(width, user, id, BENCH_TIMER_BASE, BENCH_TIMER_SIZE)
            .instantiate_named(c, "bench_timer");
        let clint = Clint::new(width, user, id, CLINT_BASE, self.clock_hz, TIME_HZ).instantiate(c);
        clint.time_reset_n.connect(c.uint(1, 1));
        let interrupt = clint.boundary.timer_interrupt;
        let irq = interrupt.mux(c.uint(1 << 7, 32), c.uint(0, 32));
        let display = BusIo::instantiate_named(c, "display", &display_def);
        link! {
            finisher.bus := xbar.finisher;
            timer.bus := xbar.bench_timer;
            clint.bus := xbar.clint;
            core.irq := irq;
            debugger.irq := irq;
            display.bus := xbar.display.expect("simulation display port");
        }

        for (name, bus, base, slave_addr) in [
            ("arm", xbar.arm, ARM_BASE, ARM_SLAVE_ADDR),
            ("scan", xbar.scan, SCAN_BASE, SCAN_SLAVE_ADDR),
            ("motion", xbar.motion, MOTION_BASE, MOTION_SLAVE_ADDR),
        ] {
            let bus = bus.expect("simulation I2C port");
            let device = if let Some(read) = &i2c_read {
                let parameter = I2cMasterParameter::new(
                    width,
                    user,
                    id,
                    base,
                    self.clock_hz,
                    I2C_HZ,
                    slave_addr,
                );
                let def = i2c::define(c, name, parameter, read, &bus_write);
                I2cMasterIo::instantiate_named(c, name, &def).bus
            } else {
                BusIo::instantiate_named(c, name, &dpi_def).bus
            };
            link!(device := bus);
        }
        xbar.attach_tcm(c, &map);
    }
}

nzea::interface! {
    struct I2cReadIo(width: u32) {
        clock: Input(Clock),
        enable: Input(Bool),
        addr: Input(UInt(width)),
        rdata: Output(UInt(width)),
    }
}

fn i2c_read_definition<'a>(c: &'a Circuit, width: u32) -> Definition<'a> {
    let ports = I2cReadIo::ports(width);
    c.ext_module("NzeaDpiI2cRead", "NzeaDpiI2cRead", &ports, &[])
}

fn delay_at(hz: u32, cycles: u32, bus_hz: u32) -> u32 {
    let scaled = u64::from(cycles) * u64::from(bus_hz);
    let latency = (scaled + u64::from(hz) - 1) / u64::from(hz);
    u32::try_from(latency.max(1)).expect("bridge latency exceeds u32")
}

fn dpi_slave_wrapper<'a>(
    c: &'a Circuit,
    bus: LiteBusPort<'a>,
    delay: Option<&Definition<'_>>,
    dpi_def: &Definition<'_>,
) {
    let bus = if let Some(def) = delay {
        let delay = LiteBusDelayIo::instantiate_named(c, "delay", def);
        link!(delay.in_bus := bus);
        delay.out
    } else {
        bus
    };
    let dpi = BusIo::instantiate_named(c, "dpi", dpi_def);
    link!(dpi.bus := bus);
}

#[nzea::named]
fn uart_tx_bridge(c: &Circuit, width: u32, clock_hz: u32, write_def: &Definition<'_>) {
    let (io, _domain) = UartTxBridgeIo::bind_in_domain(c);
    let domain = c.current_domain();
    let bit_period = clock_hz / LINE_HZ;
    assert!(
        bit_period >= 4,
        "UART bit period of {bit_period} cycles is too short to decode"
    );
    let bit_ticks = bit_period + 1;
    let sample_delay = bit_period + bit_ticks / 2;
    let timer_width = ceil_log2(sample_delay + 1).max(1);
    let state = domain.reg_init(c.uint(0, 2));
    let timer = domain.reg_init(c.uint(0, timer_width));
    let bit_index = domain.reg_init(c.uint(0, 4));
    let data = domain.reg_init(c.uint(0, 8));
    let zero_timer = c.uint(0, timer_width);
    let one_timer = c.uint(1, timer_width);
    let state_idle = c.uint(0, 2);
    let state_data = c.uint(1, 2);
    let state_stop = c.uint(2, 2);

    when! {
        state.eq(state_idle) => {
            when!(!io.txd => {
                state.connect(state_data);
                bit_index.connect(c.uint(0, 4));
                timer.connect(c.uint(u64::from(sample_delay), timer_width));
                data.connect(c.uint(0, 8));
            });
        }
        state.eq(state_data) => {
            when! {
                timer.eq(zero_timer) => {
                    when! {
                        bit_index.lt_uint(8) => {
                            data.connect(io.txd.cat(data.bits(7, 1)));
                            bit_index.connect((bit_index + c.uint(1, 4)).bits(3, 0));
                            timer.connect(c.uint(u64::from(bit_ticks - 1), timer_width));
                        }
                        _ => {
                            state.connect(state_stop);
                            timer.connect(c.uint(u64::from(bit_ticks / 2 - 1), timer_width));
                        }
                    }
                }
                _ => timer.connect((timer - one_timer).bits(timer_width - 1, 0)),
            }
        }
        timer.eq(zero_timer) => state.connect(state_idle),
        _ => timer.connect((timer - one_timer).bits(timer_width - 1, 0)),
    }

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
