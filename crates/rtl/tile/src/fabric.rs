use nzea::{Circuit, Interface, bundle, link};
use rtl_cache::{CacheConfig, CacheParameter, DCache, ICache};
use rtl_common::fabric::{
    AddressMap, LiteBus, LiteBusCrossbar, LiteBusPort, LiteBusShape, RoToRw, SlaveKind, WidenUser,
};
use rtl_core::{Core, CoreConfig, CoreIo};

bundle! {
    pub struct TileXbar(shape: LiteBusShape, sim: bool, tcm: bool) {
        ibus: Flipped(LiteBus(shape)),
        dbus: Flipped(LiteBus(shape)),
        ram: LiteBus(shape),
        uart as "uart16550": LiteBus(shape),
        finisher: LiteBus(shape),
        bench_timer: LiteBus(shape),
        clint: LiteBus(shape),
        #[when(sim)]
        display: LiteBus(shape),
        #[when(sim)]
        arm: LiteBus(shape),
        #[when(sim)]
        scan: LiteBus(shape),
        #[when(sim)]
        motion: LiteBus(shape),
        #[when(tcm)]
        itcm: LiteBus(shape),
        #[when(tcm)]
        dtcm: LiteBus(shape),
    }
}

pub struct TileFabric<'a> {
    pub map: AddressMap,
    pub core: CoreIo<'a>,
    pub xbar: TileXbar<'a>,
}

#[track_caller]
pub fn assemble_fabric<'a>(
    c: &'a Circuit,
    map: AddressMap,
    core_config: CoreConfig,
    icache: Option<CacheConfig>,
    dcache: Option<CacheConfig>,
) -> TileFabric<'a> {
    let fabric = LiteBusCrossbar::new(map, core_config.width(), 4);
    let map = &fabric.map;
    let xbar = TileXbar::bind_nexus(&fabric.instantiate_nexus(c));
    let core = CoreIo::instance(&c.instance(
        "core",
        &Core(core_config).define_with_mmio(c, &map.mmio_ranges()),
    ));
    core.connect_domain(c);
    let cache = |bus: LiteBusPort<'a>, config| {
        let shape = bus.shape();
        CacheParameter {
            addr_width: shape.addr_width,
            data_width: shape.width,
            user_width: shape.user_width,
            id_width: shape.id_width,
            config,
            cacheable: map
                .slaves
                .iter()
                .filter(|slave| slave.kind == SlaveKind::Memory)
                .map(|slave| rtl_cache::AddrRange::new(slave.range.base(), slave.range.size()))
                .collect(),
            outstanding: fabric.outstanding,
        }
    };
    if let Some(cfg) = icache {
        let icfg = cache(core.ibus, cfg);
        link!(xbar.ibus := WidenUser := ICache(icfg) := core.ibus);
    } else {
        link!(xbar.ibus := WidenUser := RoToRw := core.ibus);
    }
    if let Some(cfg) = dcache {
        let dcfg = cache(core.dbus, cfg);
        link!(xbar.dbus := DCache(dcfg) := core.dbus);
    } else {
        link!(xbar.dbus := core.dbus);
    }
    TileFabric {
        map: fabric.map,
        core,
        xbar,
    }
}
