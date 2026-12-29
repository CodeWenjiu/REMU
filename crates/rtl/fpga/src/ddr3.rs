remu_macro::mod_prv!(controller);

use nzea::{
    Circuit, Generator,
    Type::{Bool, Clock, UInt},
    interface,
};
use rtl_common::fabric::{LiteBus, LiteBusShape};

use controller::build;

pub(crate) const ADDR_WIDTH: u32 = 15;
pub(crate) const BA_WIDTH: u32 = 3;
pub(crate) const DM_WIDTH: u32 = 2;
pub(crate) const DQ_WIDTH: u32 = 16;
pub(crate) const DQS_WIDTH: u32 = 2;
pub(crate) const BEATS: u32 = 4;
pub(crate) const DQ_WORD_WIDTH: u32 = BEATS * DQ_WIDTH;
pub(crate) const DQS_WORD_WIDTH: u32 = BEATS * DQS_WIDTH;
pub(crate) const DM_WORD_WIDTH: u32 = BEATS * DM_WIDTH;
pub(crate) const TAP_WIDTH: u32 = 5;
pub(crate) const TAP_LANES: u32 = 2;
pub(crate) const TAP_BITS: u32 = TAP_WIDTH * TAP_LANES;
pub(crate) const BUS_DATA_WIDTH: u32 = 128;
pub(crate) const BUS_USER_WIDTH: u32 = 1;
pub(crate) const BUS_ID_WIDTH: u32 = 1;

interface! {
    pub struct Ddr3Io() {
        clock: Input(Clock),
        reset_n: Input(Bool),
        dq_out as "DDR3_DQ_OUT": Output(UInt(DQ_WORD_WIDTH)),
        dq_oe as "DDR3_DQ_OE": Output(Bool),
        dqs_out as "DDR3_DQS_OUT": Output(UInt(DQS_WORD_WIDTH)),
        dqs_oe as "DDR3_DQS_OE": Output(Bool),
        addr as "DDR3_ADDR": Output(UInt(2 * ADDR_WIDTH)),
        ba as "DDR3_BA": Output(UInt(2 * BA_WIDTH)),
        dm as "DDR3_DM": Output(UInt(DM_WORD_WIDTH)),
        ras_n as "DDR3_RAS_N": Output(UInt(2)),
        cas_n as "DDR3_CAS_N": Output(UInt(2)),
        we_n as "DDR3_WE_N": Output(UInt(2)),
        cke as "DDR3_CKE": Output(Bool),
        odt as "DDR3_ODT": Output(Bool),
        device_reset_n as "DDR3_RESET_N": Output(Bool),
        dq_in as "DDR3_DQ_IN": Input(UInt(DQ_WORD_WIDTH)),
        delay_tap: Output(UInt(TAP_BITS)),
        bus: Input(LiteBus(LiteBusShape::with_data(32, 128, 1, 1, true))),
        calibrated: Output(Bool),
    }
}

pub struct Ddr3;

impl Generator for Ddr3 {
    const NAME: &'static str = "Ddr3";
    type Io<'a> = Ddr3Io<'a>;

    fn parameters(&self) {}

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        build(c, io);
    }
}
