use nzea::{
    Circuit, Generator, Port,
    Type::{Bool, Clock},
    Value,
};
use rtl_cache::{CacheConfig, CacheParameter, DCache, ICache};
use rtl_common::fabric::{
    AddrRange, AddressMap, LiteBusCrossbar, LiteBusCrossbarIo, LiteBusRoToRw, LiteBusUserWiden,
    MasterPort, SlaveKind, SlavePort, connect_master_to_slave,
};
use rtl_common::signals;
use rtl_core::{Core, CoreConfig, CoreIo, Xlen};
use rtl_device::{
    BenchTimer, Clint, ClintPins, FinisherPins, LocalRam, RamFabricSlave, RamPins,
    SifiveTestFinisher, Uart, UartPins,
};
use rtl_platform::*;

pub struct TileFabric<'a> {
    pub map: AddressMap,
    pub core: CoreIo<'a>,
    pub xbar: LiteBusCrossbarIo<'a>,
}

#[track_caller]
pub fn assemble_fabric<'a>(
    c: &'a Circuit,
    map: AddressMap,
    core_config: CoreConfig,
    icache: Option<CacheConfig>,
    dcache: Option<CacheConfig>,
    clock: Value<'a>,
    reset_n: Value<'a>,
) -> TileFabric<'a> {
    let w = core_config.width();
    let fabric = LiteBusCrossbar::new(map, w, 4);
    let map = &fabric.map;
    let user = map.user_width();
    let id = map.id_width();
    let xbar = fabric.instantiate(c, "xbar");
    xbar.clock.connect(clock);
    xbar.reset_n.connect(reset_n);
    let core = CoreIo::instance(&c.instance(
        "core",
        &Core(core_config).define_with_mmio(c, &map.mmio_ranges()),
    ));
    core.clock.connect(clock);
    core.reset_n.connect(reset_n);
    let cacheable: Vec<rtl_cache::AddrRange> = map
        .slaves
        .iter()
        .filter(|slave| slave.kind == SlaveKind::Memory)
        .map(|slave| rtl_cache::AddrRange::new(slave.range.base(), slave.range.size()))
        .collect();
    let cache_parameter = |config, user_width| CacheParameter {
        addr_width: w,
        data_width: w,
        user_width,
        id_width: id,
        config,
        cacheable: cacheable.clone(),
        outstanding: fabric.outstanding,
    };
    let ibus_user = map.master("ibus").user_width;
    let ibus = if let Some(cfg) = icache {
        let ic = ICache(cache_parameter(cfg, ibus_user)).instantiate(c, "icache");
        ic.clock.connect(clock);
        ic.reset_n.connect(reset_n);
        connect_master_to_slave(core.ibus, ic.top, false);
        ic.bottom
    } else {
        let adapter = LiteBusRoToRw::new(w, ibus_user, id).instantiate(c, "ibus");
        connect_master_to_slave(core.ibus, adapter.ro, false);
        adapter.rw
    };
    let wide = LiteBusUserWiden::new(w, ibus_user, user, id).instantiate(c, "ibusWide");
    connect_master_to_slave(ibus, wide.narrow, true);
    connect_master_to_slave(wide.wide, xbar.input(map, "ibus"), true);
    let dbus = if let Some(cfg) = dcache {
        let dc = DCache(cache_parameter(cfg, user)).instantiate(c, "dcache");
        dc.clock.connect(clock);
        dc.reset_n.connect(reset_n);
        connect_master_to_slave(core.dbus, dc.top, true);
        dc.bottom
    } else {
        core.dbus
    };
    connect_master_to_slave(dbus, xbar.input(map, "dbus"), true);
    let map = fabric.map.clone();
    TileFabric { map, core, xbar }
}

#[derive(Clone, Copy)]
pub enum Memory {
    Local,
    External { bytes: u32 },
}

#[derive(Clone, Copy)]
pub struct NzeaTile {
    pub core: CoreConfig,
    pub clock_hz: u32,
    pub icache: Option<CacheConfig>,
    pub dcache: Option<CacheConfig>,
    pub tcm: bool,
    pub memory: Memory,
}

impl NzeaTile {
    pub fn map(&self) -> AddressMap {
        let ram_bytes = match self.memory {
            Memory::Local => 128 * 1024,
            Memory::External { bytes } => bytes,
        };
        address_map(ram_bytes.into(), false, self.tcm)
    }
}

pub fn address_map(ram_bytes: u64, sim: bool, tcm: bool) -> AddressMap {
    let slave = |name, base, size, kind| SlavePort::new(name, AddrRange::new(base, size), kind, 1);
    let mut slaves = vec![slave("ram", RAM_BASE, ram_bytes, SlaveKind::Memory)];
    slaves.extend(peripherals(sim));
    if tcm {
        slaves.extend([
            slave("itcm", 0x2000_0000, 32 * 1024, SlaveKind::Local),
            slave("dtcm", 0x2000_8000, 16 * 1024, SlaveKind::Local),
        ]);
    }
    AddressMap::new(
        vec![
            MasterPort::new("ibus", 4, 1, true),
            MasterPort::new("dbus", 6, 1, false),
        ],
        slaves,
    )
}

nzea::interface! {
    pub struct NzeaTileIo() {
        clock: Input(Clock),
        reset: Input(Bool),
        time_reset: Input(Bool),
        uart16550: Output(UartPins::ty()),
        finisher: Output(FinisherPins::ty()),
        clint: Output(ClintPins::ty()),
    }
}

impl Generator for NzeaTile {
    const NAME: &'static str = "NzeaTile";
    type Io<'a> = NzeaTileIo<'a>;

    fn parameters(&self) {}

    fn validate_parameters(&self) {
        assert_eq!(self.core.xlen, Xlen::Rv32, "the hardware UART uses RV32");
    }

    fn extra_ports(&self) -> Vec<Port<'static>> {
        vec![match self.memory {
            Memory::Local => Port::Input("ram", RamPins::ty()),
            Memory::External { .. } => Port::Output("ram", signals::dbus(self.core.width())),
        }]
    }

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let clock = io.clock;
        let reset_n = !io.reset;
        let w = self.core.width();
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
        for port in &map.slaves {
            let name = port.name.as_str();
            let bus = xbar.output(&map, name);
            let attach = |clk: Value<'a>, rst_n: Value<'a>, slave: Value<'a>| {
                clk.connect(clock);
                rst_n.connect(reset_n);
                connect_master_to_slave(bus, slave, true);
            };
            match name {
                "ram" if matches!(self.memory, Memory::External { .. }) => {
                    connect_master_to_slave(bus, c.signal("ram"), true);
                }
                "ram" => {
                    let ram = RamFabricSlave::new(w, port.range.size() as u32, user, id)
                        .instantiate(c, name);
                    attach(ram.clock, ram.reset_n, ram.bus);
                    ram.boundary
                        .field("clock")
                        .connect(c.signal("ram").field("clock"));
                }
                "itcm" | "dtcm" => {
                    let ram =
                        LocalRam::new(w, user, id, port.range.size() as u32).instantiate(c, name);
                    attach(ram.clock, ram.reset_n, ram.bus);
                }
                "uart16550" => {
                    let uart = Uart::new(w, user, id, self.clock_hz, LINE_HZ).instantiate(c, name);
                    attach(uart.clock, uart.reset_n, uart.bus);
                    io.uart16550.connect(uart.boundary);
                }
                "clint" => {
                    let clint = Clint::new(w, user, id, port.range.base(), self.clock_hz, TIME_HZ)
                        .instantiate(c, name);
                    attach(clint.clock, clint.reset_n, clint.bus);
                    clint.time_reset_n.connect(!io.time_reset);
                    let interrupt = clint.boundary.field("timer_interrupt");
                    core.irq
                        .connect(interrupt.mux(c.uint(1 << 7, 32), c.uint(0, 32)));
                    io.clint.connect(clint.boundary);
                }
                "bench_timer" => {
                    let timer = BenchTimer::new(w, user, id, port.range.base(), port.range.size())
                        .instantiate(c, name);
                    attach(timer.clock, timer.reset_n, timer.bus);
                }
                "finisher" => {
                    let finisher = SifiveTestFinisher::new(w, user, id).instantiate(c, name);
                    attach(finisher.clock, finisher.reset_n, finisher.bus);
                    io.finisher.connect(finisher.boundary);
                }
                _ => unreachable!(),
            }
        }
    }
}
