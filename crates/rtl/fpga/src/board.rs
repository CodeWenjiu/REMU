use super::{
    boot::{Blinkers, BootDdr},
    ddr3::{Ddr3, Ddr3Io, TAP_BITS},
    ila,
    memory::DdrPath,
};
use nzea::{
    Circuit, Generator, Port,
    Type::{Bool, Clock, UInt},
    Value, link,
};
use rtl_core::CoreConfig;
use rtl_tile::{Memory, NzeaTile, NzeaTileIo, TileExternalRamIo};

pub struct BoardLogic {
    pub core: CoreConfig,
    pub clock_hz: u32,
    pub boot_baud: u32,
}

nzea::interface! {
    pub struct BoardLogicIo() {
        clk50: Input(Clock),
        clk100: Input(Clock),
        clk_core: Input(Clock),
        clk_ddr: Input(Clock),
        reset_n: Input(Bool),
        locked: Input(Bool),
        taps_ready: Input(Bool),
        rxd: Input(Bool),
        led1: Output(Bool),
        led2: Output(Bool),
        txd: Output(Bool),
        ddr_reset_n: Output(Bool),
        delay_tap: Output(UInt(TAP_BITS)),
    }
}

nzea::interface! {
    struct ResetSyncIo() {
        clock: Input(Clock),
        raw_n: Input(Bool),
        sync_n: Output(Bool),
    }
}

impl Generator for BoardLogic {
    const NAME: &'static str = "BoardLogic";
    type Io<'a> = BoardLogicIo<'a>;

    fn parameters(&self) {}

    fn validate_parameters(&self) {
        self.core
            .validate()
            .expect("invalid board core configuration");
    }

    fn extra_ports(&self) -> Vec<Port<'static>> {
        Ddr3Io::ports()
            .into_iter()
            .filter(|port| match port {
                Port::Input(name, _) | Port::Output(name, _) => name.starts_with("DDR3_"),
            })
            .collect()
    }

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let reset = c.define("ResetSync", &ResetSyncIo::ports(), |c| {
            let io = ResetSyncIo::bind(c);
            let d = c.domain(io.clock, (!io.raw_n).as_async_reset());
            let first = d.reg_init_named("stage0", c.uint(0, 1));
            let second = d.reg_init_named("stage1", c.uint(0, 1));
            first.connect(c.uint(1, 1));
            second.connect(first);
            io.sync_n.connect(second);
        });
        let sync = |name: &str, clock: Value<'_>, raw: Value<'_>| {
            let inst = ResetSyncIo::instance(&c.instance(name, &reset));
            inst.clock.connect(clock);
            inst.raw_n.connect(raw);
            inst.sync_n
        };
        let clock = io.clk_core;
        let ddr_clock = io.clk_ddr;
        let button = io.reset_n;
        let locked = io.locked;
        let taps_ready = io.taps_ready;
        ila::clock(io.clk50);
        ila::mark("buttonPin", button);
        let stable = button & locked;
        let ddr_n = sync("ddr3Sync", ddr_clock, stable & taps_ready);
        ila::mark("ddr3Reset", !ddr_n);
        io.ddr_reset_n.connect(ddr_n);
        let ddr_instance = c.instance("ddr3", &Ddr3.define(c));
        let ddr = Ddr3Io::instance(&ddr_instance);
        ddr.clock.connect(ddr_clock);
        ddr.reset_n.connect(ddr_n);
        io.delay_tap.connect(ddr.delay_tap);
        for port in self.extra_ports() {
            match port {
                Port::Output(name, _) => c.signal(name).connect(ddr_instance.signal(name)),
                Port::Input(name, _) => ddr_instance.signal(name).connect(c.signal(name)),
            }
        }
        let ready = sync("readySync", clock, ddr.calibrated);
        ila::mark("ddr3Ready", ready);
        let boot_n = sync("bootSync", clock, stable & ready);
        ila::mark("bootReset", !boot_n);
        let boot = BootDdr::new(self.clock_hz, self.boot_baud).instantiate_named(c, "boot");
        boot.clock.connect(clock);
        boot.reset_n.connect(boot_n);
        boot.rxd.connect(io.rxd);
        ila::mark("bootHoldN", boot.boot_hold_n);
        let core_n = sync("coreSync", clock, stable & ready & boot.boot_hold_n);
        ila::mark("coreReset", !core_n);
        let time_n = sync("timeSync", clock, stable);
        ila::mark("timeReset", !time_n);
        let tile = NzeaTile {
            core: self.core,
            clock_hz: self.clock_hz,
            icache: None,
            dcache: None,
            tcm: false,
            memory: Memory::External {
                bytes: 512 * 1024 * 1024,
            },
        };
        let tile_instance = c.instance("tile", &tile.define(c));
        let tile = NzeaTileIo::instance(&tile_instance);
        tile.clock.connect(clock);
        tile.reset.connect(!core_n);
        tile.time_reset.connect(!time_n);
        io.txd.connect(tile.uart16550.txd);
        let path = DdrPath.instantiate_named(c, "memory");
        path.near_clock.connect(clock);
        path.near_reset_n.connect(boot_n);
        path.far_clock.connect(ddr_clock);
        path.far_reset_n.connect(ddr_n);
        path.core_held.connect(!core_n);
        link! {
            path.core := TileExternalRamIo::instance(&tile_instance).ram;
            path.load := boot.load;
            ddr.bus := path.ddr;
        }
        let blink = Blinkers.instantiate(c);
        blink.clock50.connect(io.clk50);
        let board50_n = sync("board50Sync", io.clk50, button);
        blink.reset_n50.connect(board50_n);
        ila::mark("board50Reset", !board50_n);
        blink.clock100.connect(io.clk100);
        let board100_n = sync("board100Sync", io.clk100, stable);
        blink.reset_n100.connect(board100_n);
        ila::mark("board100Reset", !board100_n);
        let finished = tile.finisher.finished;
        blink.finished.connect(finished);
        ila::mark("finished", finished);
        ila::mark("pllLocked", locked);
        ila::mark("ddr3TapsReady", taps_ready);
        io.led1.connect(blink.led1);
        io.led2.connect(blink.led2);
    }
}
