use super::{
    boot::{Blinkers, BlinkersIo, BootDdr, BootDdrIo},
    ddr3::{Ddr3, Ddr3Io},
    ila,
    memory::{DdrPath, DdrPathIo},
};
use nzea::{
    Circuit, Generator, Port,
    Type::{Bool, Clock},
    Value,
};
use nzea_core::CoreConfig;
use nzea_rtl::fabric::connect_master_to_slave;
use nzea_tile::{Memory, NzeaTile};

pub struct BoardLogic {
    pub core: CoreConfig,
    pub clock_hz: u32,
    pub boot_baud: u32,
}

impl Generator for BoardLogic {
    const NAME: &'static str = "BoardLogic";

    fn ports(&self) -> Vec<Port<'static>> {
        let mut ports = vec![
            Port::Input("clk50", Clock),
            Port::Input("clk100", Clock),
            Port::Input("clkCore", Clock),
            Port::Input("clkDdr", Clock),
            Port::Input("resetN", Bool),
            Port::Input("locked", Bool),
            Port::Input("tapsReady", Bool),
            Port::Input("rxd", Bool),
            Port::Output("led1", Bool),
            Port::Output("led2", Bool),
            Port::Output("txd", Bool),
            Port::Output("ddrResetN", Bool),
        ];
        ports.extend(Ddr3Io::ports().into_iter().filter_map(|port| match port {
            Port::Output("DDR3_DELAY_TAP", ty) => Some(Port::Output("delayTap", ty)),
            Port::Input(name, _) | Port::Output(name, _) if name.starts_with("DDR3_") => Some(port),
            _ => None,
        }));
        ports
    }

    fn architecture(&self, c: &Circuit) {
        let reset = c.define(
            "ResetSync",
            &[
                Port::Input("clock", Clock),
                Port::Input("rawN", Bool),
                Port::Output("syncN", Bool),
            ],
            |c| {
                let d = c.domain(c.signal("clock"), (!c.signal("rawN")).as_async_reset());
                let first = d.reg_init("stage0", c.uint(0, 1));
                let second = d.reg_init("stage1", c.uint(0, 1));
                first.connect(c.uint(1, 1));
                second.connect(first);
                c.signal("syncN").connect(second);
            },
        );
        let sync = |name: &str, clock: Value<'_>, raw: Value<'_>| {
            let inst = c.instance(name, &reset);
            inst.signal("clock").connect(clock);
            inst.signal("rawN").connect(raw);
            inst.signal("syncN")
        };
        let clock = c.signal("clkCore");
        let ddr_clock = c.signal("clkDdr");
        let button = c.signal("resetN");
        let locked = c.signal("locked");
        let taps_ready = c.signal("tapsReady");
        ila::clock(c.signal("clk50"));
        ila::mark("buttonPin", button);
        let stable = button & locked;
        let ddr_n = sync("ddr3Sync", ddr_clock, stable & taps_ready);
        ila::mark("ddr3Reset", !ddr_n);
        c.signal("ddrResetN").connect(ddr_n);
        let ddr = c.instance("ddr3", &Ddr3.define(c));
        ddr.signal("clock").connect(ddr_clock);
        ddr.signal("resetN").connect(ddr_n);
        for port in Ddr3Io::ports() {
            match port {
                Port::Output("DDR3_DELAY_TAP", _) => {
                    c.signal("delayTap").connect(ddr.signal("DDR3_DELAY_TAP"))
                }
                Port::Output(name, _) if name.starts_with("DDR3_") => {
                    c.signal(name).connect(ddr.signal(name))
                }
                Port::Input(name, _) if name.starts_with("DDR3_") => {
                    ddr.signal(name).connect(c.signal(name))
                }
                _ => (),
            }
        }
        let ready = sync("readySync", clock, ddr.signal("calibrated"));
        ila::mark("ddr3Ready", ready);
        let boot_n = sync("bootSync", clock, stable & ready);
        ila::mark("bootReset", !boot_n);
        let boot = BootDdrIo::instance(&c.instance(
            "boot",
            &BootDdr::new(self.clock_hz, self.boot_baud).define(c),
        ));
        boot.clock.connect(clock);
        boot.reset_n.connect(boot_n);
        boot.rxd.connect(c.signal("rxd"));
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
        let tile = c.instance("tile", &tile.define(c));
        tile.signal("clock").connect(clock);
        tile.signal("reset").connect(!core_n);
        tile.signal("timeReset").connect(!time_n);
        c.signal("txd")
            .connect(tile.signal("uart16550").field("txd"));
        let path = DdrPathIo::instance(&c.instance("memory", &DdrPath.define(c)));
        path.near_clock.connect(clock);
        path.near_reset_n.connect(boot_n);
        path.far_clock.connect(ddr_clock);
        path.far_reset_n.connect(ddr_n);
        path.core_held.connect(!core_n);
        connect_master_to_slave(tile.signal("ram"), path.core, true);
        connect_master_to_slave(boot.load, path.load, true);
        connect_master_to_slave(path.ddr, ddr.signal("bus"), true);
        let blink = BlinkersIo::instance(&c.instance("blinkers", &Blinkers.define(c)));
        blink.clock50.connect(c.signal("clk50"));
        let board50_n = sync("board50Sync", c.signal("clk50"), button);
        blink.reset_n50.connect(board50_n);
        ila::mark("board50Reset", !board50_n);
        blink.clock100.connect(c.signal("clk100"));
        let board100_n = sync("board100Sync", c.signal("clk100"), stable);
        blink.reset_n100.connect(board100_n);
        ila::mark("board100Reset", !board100_n);
        let finished = tile.signal("finisher").field("finished");
        blink.finished.connect(finished);
        ila::mark("finished", finished);
        ila::mark("pllLocked", locked);
        ila::mark("ddr3TapsReady", taps_ready);
        c.signal("led1").connect(blink.led1);
        c.signal("led2").connect(blink.led2);
    }
}
