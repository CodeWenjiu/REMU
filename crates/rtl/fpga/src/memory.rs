mod adapter;
use rtl_common::fabric::cdc;
mod xdc;

use crate::ila;
use adapter::{Ddr3BusAdapter, Ddr3BusAdapterParameter};
use cdc::{LiteBusCdc, LiteBusCdcParameter};
use nzea::{
    Circuit, Generator,
    Type::{Bool, Clock},
    interface, when,
};
use rtl_common::arith::add_wrap;
use rtl_common::fabric::{LiteBus, connect_master_to_slave};

const ADDR_WIDTH: u32 = 32;
const DATA_WIDTH: u32 = 32;
const USER_WIDTH: u32 = 6;
const ID_WIDTH: u32 = 1;
const DDR_ADDR_WIDTH: u32 = 32;
const DDR_DATA_WIDTH: u32 = 128;
const DDR_USER_WIDTH: u32 = 1;
const DDR_ID_WIDTH: u32 = 1;
const BASE: u64 = 0x8000_0000;
const SYNC_STAGES: u32 = 2;

interface! {
    pub struct DdrPathIo() {
        near_clock: Input(Clock),
        near_reset_n: Input(Bool),
        far_clock: Input(Clock),
        far_reset_n: Input(Bool),
        core_held: Input(Bool),
        core: Input(rtl_common::signals::dbus(32)),
        load: Input(rtl_common::signals::dbus(32)),
        ddr: Output(rtl_common::signals::lite_bus_with_data(32, 128, 1, 1, true)),
    }
}

pub struct DdrPath;

impl Generator for DdrPath {
    const NAME: &'static str = "DdrPath";
    type Io<'a> = DdrPathIo<'a>;

    fn parameters(&self) {}

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let cdc_io = LiteBusCdc(LiteBusCdcParameter::new(
            ADDR_WIDTH,
            DATA_WIDTH,
            USER_WIDTH,
            ID_WIDTH,
            SYNC_STAGES,
        ))
        .instantiate(c, "cdc");
        let adapter_io = Ddr3BusAdapter(Ddr3BusAdapterParameter::new(
            ADDR_WIDTH, DATA_WIDTH, USER_WIDTH, ID_WIDTH, BASE,
        ))
        .instantiate(c, "adapter");

        cdc_io.near_clock.connect(io.near_clock);
        cdc_io.near_reset_n.connect(io.near_reset_n);
        cdc_io.far_clock.connect(io.far_clock);
        cdc_io.far_reset_n.connect(io.far_reset_n);
        adapter_io.clock.connect(io.far_clock);
        adapter_io.reset_n.connect(io.far_reset_n);
        connect_master_to_slave(cdc_io.far, adapter_io.narrow, true);
        connect_master_to_slave(adapter_io.ddr, io.ddr, true);

        let near_domain = c.domain(io.near_clock, (!io.near_reset_n).as_async_reset());
        let zero = c.uint(0, 1);
        let one = c.uint(1, 1);
        let serving = near_domain.reg_init("serving", zero);
        let abandoned = near_domain.reg_init("abandoned", zero);

        let core = LiteBus::bind(io.core);
        let load = LiteBus::bind(io.load);
        let cdc_near = LiteBus::bind(cdc_io.near);
        let load_wins = load.req.valid;

        cdc_near
            .req
            .valid
            .connect((core.req.valid & !io.core_held) | load_wins);
        cdc_near
            .req
            .bits
            .connect(load_wins.mux(load.req.bits, core.req.bits));
        let core_ready = !load_wins & !io.core_held & cdc_near.req.ready;
        core.req.ready.connect(core_ready);
        load.req.ready.connect(load_wins & cdc_near.req.ready);

        let near_req_fire = cdc_near.req.valid & cdc_near.req.ready;
        when(near_req_fire, || {
            serving.connect(load_wins);
            abandoned.connect(zero);
        });
        when(io.core_held & !cdc_near.req.ready & !serving, || {
            abandoned.connect(one)
        });

        let core_takes = core.resp.ready | io.core_held | abandoned;
        cdc_near
            .resp
            .ready
            .connect(serving.mux(load.resp.ready, core_takes));
        let near_resp_fire = cdc_near.resp.valid & cdc_near.resp.ready;
        when(near_resp_fire, || {
            serving.connect(zero);
            abandoned.connect(zero);
        });
        load.resp.valid.connect(cdc_near.resp.valid & serving);
        let core_resp_valid = cdc_near.resp.valid & !serving & !io.core_held & !abandoned;
        core.resp.valid.connect(core_resp_valid);
        load.resp.bits.connect(cdc_near.resp.bits);
        core.resp.bits.connect(cdc_near.resp.bits);

        let core_fire = core.req.valid & core_ready;
        let age = near_domain.reg_init("age", c.uint(0, 16));
        age.connect(add_wrap(age, c.uint(1, 16), 16));
        let latency = near_domain.reg_init("latency", c.uint(0, 16));
        let latency_max = near_domain.reg_init("latencyMax", c.uint(0, 16));
        let gap = near_domain.reg_init("gap", c.uint(0, 16));
        let gap_max = near_domain.reg_init("gapMax", c.uint(0, 16));
        when(core_resp_valid, || {
            latency.connect(age);
            when(age.gt(latency_max), || latency_max.connect(age));
        });
        when(core_fire, || {
            gap.connect(age);
            when(age.gt(gap_max), || gap_max.connect(age));
            age.connect(c.uint(1, 16));
        });
        ila::mark("ddrLatLast", latency);
        ila::mark("ddrLatMax", latency_max);
        ila::mark("ddrGapLast", gap);
        ila::mark("ddrGapMax", gap_max);
    }
}

pub fn register_xdc(registry: &mut crate::XdcRegistry) {
    register_clocked_xdc(registry, None);
}

pub(super) fn register_clocked_xdc(
    registry: &mut crate::XdcRegistry,
    independent_core_mhz: Option<f64>,
) {
    xdc::register(registry, SYNC_STAGES, independent_core_mhz);
}
