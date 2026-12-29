remu_macro::mod_prv!(fabric);

pub use fabric::{TileFabric, TileXbar, assemble_fabric};

use nzea::{
    Circuit, Generator, Port,
    Type::{Bool, Clock},
    link,
};
use rtl_cache::CacheConfig;
use rtl_common::fabric::{
    AddrRange, AddressMap, LiteBus, LiteBusShape, MasterPort, SlaveKind, SlavePort,
};
use rtl_core::{CoreConfig, Xlen};
use rtl_device::{
    BenchTimer, Clint, ClintPins, FinisherPins, LocalRam, RamFabricSlave, RamPins,
    SifiveTestFinisher, Uart, UartPins,
};
use rtl_platform::*;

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
        #[clock]
        clock: Input(Clock),
        #[reset(active_high)]
        reset: Input(Bool),
        time_reset: Input(Bool),
        uart16550: Output(UartPins()),
        finisher: Output(FinisherPins()),
        clint: Output(ClintPins()),
    }
}

nzea::interface! {
    pub struct TileLocalRamIo() {
        ram: Input(RamPins()),
    }
}

nzea::interface! {
    pub struct TileExternalRamIo(width: u32) {
        ram: Output(LiteBus(LiteBusShape::dbus(width))),
    }
}

impl Generator for NzeaTile {
    const NAME: &'static str = "NzeaTile";
    type Io<'a> = NzeaTileIo<'a>;

    fn parameters(&self) {}

    fn validate_parameters(&self) {
        self.core
            .validate()
            .expect("invalid tile core configuration");
        assert_eq!(
            self.core.isa.xlen,
            Xlen::Rv32,
            "the hardware UART uses RV32"
        );
    }

    fn extra_ports(&self) -> Vec<Port<'static>> {
        match self.memory {
            Memory::Local => TileLocalRamIo::ports(),
            Memory::External { .. } => TileExternalRamIo::ports(self.core.width()),
        }
    }

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let w = self.core.width();
        let TileFabric { map, core, xbar } =
            assemble_fabric(c, self.map(), self.core, self.icache, self.dcache);
        let user = map.user_width();
        let id = map.id_width();
        match self.memory {
            Memory::External { .. } => {
                link!(TileExternalRamIo::bind(c).ram := xbar.ram);
            }
            Memory::Local => {
                let bytes = map.slave("ram").range.size() as u32;
                let ram = RamFabricSlave::new(w, bytes, user, id).instantiate_named(c, "ram");
                link! {
                    ram.bus := xbar.ram;
                    ram.boundary := TileLocalRamIo::bind(c).ram;
                }
            }
        }
        let uart = Uart::new(w, user, id, self.clock_hz, LINE_HZ).instantiate_named(c, "uart16550");
        let finisher = SifiveTestFinisher::new(w, user, id).instantiate_named(c, "finisher");
        let timer = BenchTimer::new(w, user, id, BENCH_TIMER_BASE, BENCH_TIMER_SIZE)
            .instantiate_named(c, "bench_timer");
        let clint = Clint::new(w, user, id, CLINT_BASE, self.clock_hz, TIME_HZ)
            .instantiate_named(c, "clint");
        link! {
            uart.bus := xbar.uart;
            finisher.bus := xbar.finisher;
            timer.bus := xbar.bench_timer;
            clint.bus := xbar.clint;

            io.uart16550 := uart.boundary;
            io.finisher := finisher.boundary;
            io.clint := clint.boundary;
            clint.time_reset_n := !io.time_reset;
        }
        let interrupt = clint.boundary.timer_interrupt;
        core.irq
            .connect(interrupt.mux(c.uint(1 << 7, 32), c.uint(0, 32)));
        xbar.attach_tcm(c, &map);
    }
}

impl<'a> TileXbar<'a> {
    pub fn attach_tcm(&self, c: &'a Circuit, map: &AddressMap) {
        for (name, bus) in [("itcm", self.itcm), ("dtcm", self.dtcm)] {
            if let Some(bus) = bus {
                let shape = bus.shape();
                let bytes = map.slave(name).range.size() as u32;
                let ram = LocalRam::new(shape.width, shape.user_width, shape.id_width, bytes)
                    .instantiate_named(c, name);
                link!(ram.bus := bus);
            }
        }
    }
}
