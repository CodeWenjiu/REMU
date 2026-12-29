use super::{dpi_read_definition, dpi_read_instance, dpi_write_definition, dpi_write_instance};
use nzea::{
    Circuit, Definition, Generator,
    Type::{Bool, Clock},
    interface, link, mux_case, when,
};
use rtl_common::fabric::{LiteBus, LiteBusPort, LiteBusShape, LiteResponse};

pub(super) type IbusDpiDevice = DpiDevice<false>;
pub(super) type BusDpiDevice = DpiDevice<true>;

pub(super) struct DpiDevice<const WRITABLE: bool>(LiteBusShape);

impl<const WRITABLE: bool> DpiDevice<WRITABLE> {
    pub(super) fn new(width: u32, user_width: u32, id_width: u32) -> Self {
        Self(LiteBusShape::new(width, user_width, id_width, WRITABLE))
    }
}

interface! {
    pub(super) struct DpiDeviceIo(shape: LiteBusShape) {
        #[clock]
        clock: Input(Clock),
        #[reset(active_low)]
        reset_n as "resetN": Input(Bool),
        bus: Input(LiteBus(shape)),
    }
}

impl<const WRITABLE: bool> Generator for DpiDevice<WRITABLE> {
    const NAME: &'static str = if WRITABLE {
        "BusDpiDevice"
    } else {
        "IbusDpiDevice"
    };
    type Io<'a> = DpiDeviceIo<'a>;

    fn parameters(&self) -> LiteBusShape {
        self.0
    }

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let module = if WRITABLE {
            "NzeaDpiBusRead"
        } else {
            "NzeaDpiIbusRead"
        };
        let read = dpi_read_definition(c, module, self.0.width);
        let write = WRITABLE.then(|| dpi_write_definition(c, self.0.width));
        respond(io.bus, &read, write.as_ref());
    }
}

#[nzea::named]
pub(super) fn respond<'a>(
    bus: LiteBusPort<'a>,
    read: &Definition<'_>,
    write: Option<&Definition<'_>>,
) {
    let c = bus.value().circuit();
    let domain = c.current_domain();
    let LiteBus { req, resp: output } = *bus;
    let resp_valid = c.reg_init(c.uint(0, 1));
    let resp = LiteResponse::view(c.reg(output.bits.value().ty()));
    req.ready
        .connect((!resp_valid | output.ready) & domain.reset_n());
    let fire = req.fire();
    let data = if let Some(write) = write {
        let wen = req.bits.wen();
        let data = dpi_read_instance(c, read, fire & !wen, req.bits.addr);
        dpi_write_instance(
            c,
            write,
            domain.clock(),
            fire & wen,
            req.bits.addr,
            req.bits.wdata(),
            req.bits.wstrb().pad(32),
        );
        wen.mux(data.zero(), data)
    } else {
        dpi_read_instance(c, read, fire, req.bits.addr)
    };
    when! {
        fire => {
            resp_valid.connect(resp_valid.one());
            resp.data.connect(data);
            resp.user.connect(req.bits.user);
            resp.id.connect(req.bits.id);
        }
        output.fire() => resp_valid.connect(resp_valid.zero()),
    }
    link! {
        output.valid := resp_valid;
        output.bits := resp;
    }
}

#[nzea::named]
pub(super) fn route_data<'a>(
    core_bus: LiteBusPort<'a>,
    dev_bus: LiteBusPort<'a>,
    timer_bus: LiteBusPort<'a>,
    clint_bus: LiteBusPort<'a>,
) {
    let addr = core_bus.addr();
    let c = addr.circuit();
    let in_range = |base, size| {
        rtl_common::arith::sub_wrap(addr, addr.uint_like(base), addr.width()).lt_uint(size)
    };
    let timer_select = in_range(
        rtl_platform::BENCH_TIMER_BASE,
        rtl_platform::BENCH_TIMER_SIZE,
    );
    let clint_select = in_range(rtl_platform::CLINT_BASE, rtl_platform::CLINT_SIZE);
    let pending = c.reg_init(c.uint(0, 2));

    for (bus, select) in [
        (timer_bus, timer_select),
        (clint_bus, clint_select),
        (dev_bus, !timer_select & !clint_select),
    ] {
        link! {
            bus.req.valid := core_bus.req.valid & select;
            bus.req.bits := core_bus.req.bits;
            bus.resp.ready := core_bus.resp.ready;
        }
    }

    core_bus.req.ready.connect(mux_case(
        dev_bus.req.ready,
        &[
            (timer_select, timer_bus.req.ready),
            (clint_select, clint_bus.req.ready),
        ],
    ));
    let pending_timer = pending.eq_uint(1);
    let pending_clint = pending.eq_uint(2);
    let resp_valid = mux_case(
        dev_bus.resp.valid,
        &[
            (pending_timer, timer_bus.resp.valid),
            (pending_clint, clint_bus.resp.valid),
        ],
    );
    core_bus.resp.valid.connect(resp_valid);
    core_bus.resp.bits.value().connect(mux_case(
        dev_bus.resp.bits.value(),
        &[
            (pending_timer, timer_bus.resp.bits.value()),
            (pending_clint, clint_bus.resp.bits.value()),
        ],
    ));

    when! {
        core_bus.req.fire() => pending.connect(mux_case(
            c.uint(0, 2),
            &[(timer_select, c.uint(1, 2)), (clint_select, c.uint(2, 2))],
        )),
        core_bus.resp.fire() => pending.connect(c.uint(0, 2)),
    }
}
