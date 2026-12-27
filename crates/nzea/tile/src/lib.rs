use nzea::{
    Circuit, Generator, Port,
    Type::{Bool, Clock},
    Value,
};
use nzea_cache::{CacheConfig, CacheParameter, DCache, ICache};
use nzea_core::{Core, CoreConfig, CoreIo, Xlen};
use nzea_device::{
    BenchTimer, Clint, ClintPins, FinisherPins, LocalRam, RamFabricSlave, RamPins,
    SifiveTestFinisher, Uart, UartPins,
};
use nzea_platform::*;
use nzea_rtl::fabric::{
    AddrRange, AddressMap, LiteBusCrossbar, LiteBusCrossbarIo, LiteBusRoToRw, LiteBusUserWiden,
    MasterPort, SlaveKind, SlavePort, connect_master_to_slave,
};
use nzea_rtl::signals;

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
    let xbar = LiteBusCrossbarIo::instance(&c.instance("xbar", &fabric.define(c)));
    xbar.clock.connect(clock);
    xbar.reset_n.connect(reset_n);
    let core = CoreIo::instance_with_config(
        &c.instance(
            "core",
            &Core(core_config).define_with_mmio(c, &map.mmio_ranges()),
        ),
        core_config,
    );
    core.clock.connect(clock);
    core.reset_n.connect(reset_n);
    let cacheable: Vec<nzea_cache::AddrRange> = map
        .slaves
        .iter()
        .filter(|slave| slave.kind == SlaveKind::Memory)
        .map(|slave| nzea_cache::AddrRange::new(slave.range.base(), slave.range.size()))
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
        let ic = c.instance("icache", &ICache(cache_parameter(cfg, ibus_user)).define(c));
        ic.signal("clock").connect(clock);
        ic.signal("resetN").connect(reset_n);
        connect_master_to_slave(core.ibus, ic.signal("top"), false);
        ic.signal("bottom")
    } else {
        let adapter = c.instance("ibus", &LiteBusRoToRw::new(w, ibus_user, id).define(c));
        connect_master_to_slave(core.ibus, adapter.signal("ro"), false);
        adapter.signal("rw")
    };
    let wide = c.instance(
        "ibusWide",
        &LiteBusUserWiden::new(w, ibus_user, user, id).define(c),
    );
    connect_master_to_slave(ibus, wide.signal("narrow"), true);
    connect_master_to_slave(wide.signal("wide"), xbar.input(map, "ibus"), true);
    let dbus = if let Some(cfg) = dcache {
        let dc = c.instance("dcache", &DCache(cache_parameter(cfg, user)).define(c));
        dc.signal("clock").connect(clock);
        dc.signal("resetN").connect(reset_n);
        connect_master_to_slave(core.dbus, dc.signal("top"), true);
        dc.signal("bottom")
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

impl Generator for NzeaTile {
    const NAME: &'static str = "NzeaTile";
    fn ports(&self) -> Vec<Port<'static>> {
        assert_eq!(self.core.xlen, Xlen::Rv32, "the hardware UART uses RV32");
        let mut ports = vec![
            Port::Input("clock", Clock),
            Port::Input("reset", Bool),
            Port::Input("timeReset", Bool),
            Port::Output("uart16550", UartPins::ty()),
            Port::Output("finisher", FinisherPins::ty()),
            Port::Output("clint", ClintPins::ty()),
        ];
        ports.push(match self.memory {
            Memory::Local => Port::Input("ram", RamPins::ty()),
            Memory::External { .. } => Port::Output("ram", signals::dbus(self.core.width())),
        });
        ports
    }
    fn architecture(&self, c: &Circuit) {
        let clock = c.signal("clock");
        let reset_n = !c.signal("reset");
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
            let def = match name {
                "ram" if matches!(self.memory, Memory::External { .. }) => {
                    connect_master_to_slave(bus, c.signal("ram"), true);
                    continue;
                }
                "ram" => RamFabricSlave::new(w, port.range.size() as u32, user, id).define(c),
                "itcm" | "dtcm" => LocalRam::new(w, user, id, port.range.size() as u32).define(c),
                "uart16550" => Uart::new(w, user, id, self.clock_hz, LINE_HZ).define(c),
                "clint" => {
                    Clint::new(w, user, id, port.range.base(), self.clock_hz, TIME_HZ).define(c)
                }
                "bench_timer" => {
                    BenchTimer::new(w, user, id, port.range.base(), port.range.size()).define(c)
                }
                "finisher" => SifiveTestFinisher::new(w, user, id).define(c),
                _ => unreachable!(),
            };
            let device = c.instance(name, &def);
            device.signal("clock").connect(clock);
            device.signal("resetN").connect(reset_n);
            connect_master_to_slave(bus, device.signal("bus"), true);
            if name == "ram" {
                device
                    .signal("boundary")
                    .field("clock")
                    .connect(c.signal("ram").field("clock"));
            }
            if name == "clint" {
                device.signal("timeResetN").connect(!c.signal("timeReset"));
                let interrupt = device.signal("boundary").field("timer_interrupt");
                core.irq
                    .connect(interrupt.mux(c.uint(1 << 7, 32), c.uint(0, 32)));
            }
            if matches!(name, "uart16550" | "clint" | "finisher") {
                c.signal(name).connect(device.signal("boundary"));
            }
        }
    }
}
