use nzea::{
    BundleView, Circuit, Decoupled, Type,
    Type::{Bool, UInt},
    Value, bundle,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiteBusShape {
    pub addr_width: u32,
    pub width: u32,
    pub user_width: u32,
    pub id_width: u32,
    pub writable: bool,
}

impl LiteBusShape {
    #[track_caller]
    pub fn new(width: u32, user_width: u32, id_width: u32, writable: bool) -> Self {
        assert!(
            width <= 64,
            "bus width must be at most 64 bits, got {width}"
        );
        Self::with_data(width, width, user_width, id_width, writable)
    }

    #[track_caller]
    pub fn with_data(
        addr_width: u32,
        width: u32,
        user_width: u32,
        id_width: u32,
        writable: bool,
    ) -> Self {
        assert!(
            width >= 8 && width.is_multiple_of(8),
            "bus width must be a positive whole number of bytes, got {width}"
        );
        assert!(addr_width > 0, "address width must be >= 1");
        assert!(user_width >= 1, "user width must be >= 1");
        assert!(id_width >= 1, "id width must be >= 1");
        Self {
            addr_width,
            width,
            user_width,
            id_width,
            writable,
        }
    }

    pub fn ibus(width: u32) -> Self {
        Self::with_data(width, width, 4, 1, false)
    }

    pub fn dbus(width: u32) -> Self {
        Self::with_data(width, width, 6, 1, true)
    }

    pub fn ty(self) -> Type {
        LiteBus::ty(self)
    }

    pub fn wire<'a>(self, c: &'a Circuit, name: &str) -> Value<'a> {
        c.wire_named(name, self.ty())
    }
}

bundle! {
    pub struct LiteRequest(shape: LiteBusShape) {
        addr: UInt(shape.addr_width),
        #[when(shape.writable)]
        wdata: UInt(shape.width),
        #[when(shape.writable)]
        wen: Bool,
        #[when(shape.writable)]
        wstrb: UInt(shape.width / 8),
        user: UInt(shape.user_width),
        id: UInt(shape.id_width),
    }
}

impl<'a> LiteRequest<'a> {
    #[track_caller]
    pub fn wdata(self) -> Value<'a> {
        self.wdata.expect("write data requires a writable LiteBus")
    }

    #[track_caller]
    pub fn wen(self) -> Value<'a> {
        self.wen.expect("write enable requires a writable LiteBus")
    }

    #[track_caller]
    pub fn wstrb(self) -> Value<'a> {
        self.wstrb
            .expect("write strobes require a writable LiteBus")
    }
}

bundle! {
    pub struct LiteResponse(shape: LiteBusShape) {
        data: UInt(shape.width),
        user: UInt(shape.user_width),
        id: UInt(shape.id_width),
    }
}

bundle! {
    pub struct LiteBus(shape: LiteBusShape) {
        req: Decoupled(LiteRequest(shape)),
        resp: Flipped(Decoupled(LiteResponse(shape))),
    }
}

pub type LiteBusPort<'a> = BundleView<'a, LiteBus<'a>>;

impl<'a> From<LiteBusPort<'a>> for LiteBus<'a> {
    fn from(bus: BundleView<'a, Self>) -> Self {
        *bus
    }
}

impl<'a> LiteBus<'a> {
    #[track_caller]
    pub fn shape(self) -> LiteBusShape {
        LiteBusShape::with_data(
            self.addr().width(),
            self.resp_data().width(),
            self.req_user().width(),
            self.req_id().width(),
            self.req.bits.wdata.is_some(),
        )
    }

    #[track_caller]
    pub fn addr(self) -> Value<'a> {
        self.req.bits.addr
    }

    #[track_caller]
    pub fn wdata(self) -> Value<'a> {
        self.req.bits.wdata()
    }

    #[track_caller]
    pub fn wen(self) -> Value<'a> {
        self.req.bits.wen()
    }

    #[track_caller]
    pub fn wstrb(self) -> Value<'a> {
        self.req.bits.wstrb()
    }

    #[track_caller]
    pub fn req_user(self) -> Value<'a> {
        self.req.bits.user
    }

    #[track_caller]
    pub fn req_id(self) -> Value<'a> {
        self.req.bits.id
    }

    #[track_caller]
    pub fn resp_data(self) -> Value<'a> {
        self.resp.bits.data
    }

    #[track_caller]
    pub fn resp_user(self) -> Value<'a> {
        self.resp.bits.user
    }

    #[track_caller]
    pub fn resp_id(self) -> Value<'a> {
        self.resp.bits.id
    }
}

#[track_caller]
pub fn copy_request_bits<'a>(
    dst: impl Into<LiteRequest<'a>>,
    src: impl Into<LiteRequest<'a>>,
    writable: bool,
) {
    let dst: LiteRequest<'a> = dst.into();
    let src: LiteRequest<'a> = src.into();
    dst.addr.connect(src.addr);
    dst.user.connect(src.user);
    dst.id.connect(src.id);
    if writable {
        dst.wdata().connect(src.wdata());
        dst.wen().connect(src.wen());
        dst.wstrb().connect(src.wstrb());
    }
}

#[track_caller]
pub fn copy_response_bits<'a>(dst: impl Into<LiteResponse<'a>>, src: impl Into<LiteResponse<'a>>) {
    let dst: LiteResponse<'a> = dst.into();
    let src: LiteResponse<'a> = src.into();
    dst.data.connect(src.data);
    dst.user.connect(src.user);
    dst.id.connect(src.id);
}

#[track_caller]
pub fn connect_decoupled<'a>(dst: Decoupled<'a>, src: Decoupled<'a>) {
    dst.valid.connect(src.valid);
    dst.bits.connect(src.bits);
    src.ready.connect(dst.ready);
}

#[track_caller]
pub fn connect_master_to_slave<'a>(
    master: impl Into<LiteBus<'a>>,
    slave: impl Into<LiteBus<'a>>,
    writable: bool,
) {
    let master: LiteBus<'a> = master.into();
    let slave: LiteBus<'a> = slave.into();
    slave.req.valid.connect(master.req.valid);
    copy_request_bits(*slave.req.bits, *master.req.bits, writable);
    master.req.ready.connect(slave.req.ready);
    master.resp.valid.connect(slave.resp.valid);
    copy_response_bits(*master.resp.bits, *slave.resp.bits);
    slave.resp.ready.connect(master.resp.ready);
}
