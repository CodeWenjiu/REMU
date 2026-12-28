use super::{DDR_ADDR_WIDTH, DDR_DATA_WIDTH, DDR_ID_WIDTH, DDR_USER_WIDTH};
use nzea::{
    Circuit, Generator,
    Type::{Bool, Clock},
    interface, when,
};
use rtl_common::fabric::LiteBus;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Ddr3BusAdapterParameter {
    pub addr_width: u32,
    pub data_width: u32,
    pub user_width: u32,
    pub id_width: u32,
    pub base: u64,
}

impl Ddr3BusAdapterParameter {
    pub(super) fn new(
        addr_width: u32,
        data_width: u32,
        user_width: u32,
        id_width: u32,
        base: u64,
    ) -> Self {
        let parameter = Self {
            addr_width,
            data_width,
            user_width,
            id_width,
            base,
        };
        parameter.validate();
        parameter
    }

    #[track_caller]
    fn validate(&self) {
        assert!(
            self.addr_width >= DDR_ADDR_WIDTH,
            "addr_width must be >= {DDR_ADDR_WIDTH}"
        );
        assert!(self.user_width >= 1, "user_width must be >= 1");
        assert!(self.id_width >= 1, "id_width must be >= 1");
        assert!(
            DDR_DATA_WIDTH.is_multiple_of(self.data_width),
            "data_width must divide the burst's {DDR_DATA_WIDTH} bits"
        );
    }
}

interface! {
    pub(super) struct Ddr3BusAdapterIo(p: Ddr3BusAdapterParameter) {
        clock: Input(Clock),
        reset_n: Input(Bool),
        narrow: Input(rtl_common::signals::lite_bus_with_data(
            p.addr_width,
            p.data_width,
            p.user_width,
            p.id_width,
            true,
        )),
        ddr: Output(rtl_common::signals::lite_bus_with_data(
            DDR_ADDR_WIDTH,
            DDR_DATA_WIDTH,
            DDR_USER_WIDTH,
            DDR_ID_WIDTH,
            true,
        )),
    }
}

pub(super) struct Ddr3BusAdapter(pub Ddr3BusAdapterParameter);

impl Generator for Ddr3BusAdapter {
    const NAME: &'static str = "Ddr3BusAdapter";
    type Io<'a> = Ddr3BusAdapterIo<'a>;

    fn parameters(&self) -> Ddr3BusAdapterParameter {
        self.0
    }

    fn validate_parameters(&self) {
        self.0.validate();
    }

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let p = self.0;
        let domain = c.domain(io.clock, (!io.reset_n).as_async_reset());
        let narrow = LiteBus::bind(io.narrow);
        let ddr = LiteBus::bind(io.ddr);

        let s_idle = 0;
        let s_req = 1;
        let s_resp = 2;
        let s_hold = 3;
        let width = 2;
        let idle = c.uint(s_idle, width);
        let req = c.uint(s_req, width);
        let resp = c.uint(s_resp, width);
        let hold = c.uint(s_hold, width);
        let one = c.uint(1, 1);

        let state = domain.reg_init("state", idle);
        let held = domain.reg("held", narrow.req.bits.ty());
        let read_word = domain.reg_init("readWord", c.uint(0, p.data_width));

        narrow.req.ready.connect(state.eq(idle));
        let narrow_req_fire = narrow.req.valid & narrow.req.ready;
        when(narrow_req_fire, || {
            held.connect(narrow.req.bits);
            state.connect(req);
        });

        let held_addr = held.field("addr");
        let byte_offset = held_addr.bits(3, 0);
        let bit_offset = byte_offset.cat(c.uint(0, 3));
        let base = c.uint(p.base, p.addr_width);
        let burst_addr = (held_addr - base).bits(p.addr_width - 1, 0);
        let wide_data = (held.field("wdata") << bit_offset).bits(DDR_DATA_WIDTH - 1, 0);
        let wide_strb = (held.field("wstrb") << byte_offset).bits(DDR_DATA_WIDTH / 8 - 1, 0);

        ddr.req.valid.connect(state.eq(req));
        ddr.req.bits.field("addr").connect(burst_addr);
        ddr.req.bits.field("wdata").connect(wide_data);
        ddr.req.bits.field("wstrb").connect(wide_strb);
        ddr.req.bits.field("wen").connect(held.field("wen"));
        ddr.req
            .bits
            .field("user")
            .connect(c.uint(0, DDR_USER_WIDTH));
        ddr.req.bits.field("id").connect(c.uint(0, DDR_ID_WIDTH));
        ddr.resp.ready.connect(one);

        let ddr_req_fire = ddr.req.valid & ddr.req.ready;
        when(ddr_req_fire, || state.connect(resp));

        let ddr_resp_fire = state.eq(resp) & ddr.resp.valid;
        let resp_data = ddr.resp.bits.field("data");
        when(ddr_resp_fire, || {
            read_word.connect((resp_data >> bit_offset).bits(p.data_width - 1, 0));
            state.connect(hold);
        });

        narrow.resp.valid.connect(state.eq(hold));
        narrow.resp.bits.field("data").connect(read_word);
        narrow.resp.bits.field("user").connect(held.field("user"));
        narrow.resp.bits.field("id").connect(held.field("id"));
        let narrow_resp_fire = narrow.resp.valid & narrow.resp.ready;
        when(narrow_resp_fire, || state.connect(idle));
    }
}
