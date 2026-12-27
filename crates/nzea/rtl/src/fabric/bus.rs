use nzea::{Circuit, Decoupled, Type, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiteBusShape {
    pub width: u32,
    pub user_width: u32,
    pub id_width: u32,
    pub writable: bool,
}

impl LiteBusShape {
    #[track_caller]
    pub fn new(width: u32, user_width: u32, id_width: u32, writable: bool) -> Self {
        assert!(
            width >= 8 && width.is_multiple_of(8),
            "bus width must be a positive whole number of bytes, got {width}"
        );
        assert!(
            width <= 64,
            "bus width must be at most 64 bits, got {width}"
        );
        assert!(user_width >= 1, "user width must be >= 1");
        assert!(id_width >= 1, "id width must be >= 1");
        Self {
            width,
            user_width,
            id_width,
            writable,
        }
    }

    pub fn ty(self) -> Type {
        crate::signals::lite_bus(self.width, self.user_width, self.id_width, self.writable)
    }

    pub fn wire<'a>(self, c: &'a Circuit, name: &str) -> Value<'a> {
        c.wire(name, self.ty())
    }
}

#[derive(Clone, Copy)]
pub struct LiteBus<'a> {
    pub req: Decoupled<'a>,
    pub resp: Decoupled<'a>,
}

impl<'a> From<Value<'a>> for LiteBus<'a> {
    fn from(value: Value<'a>) -> Self {
        Self::bind(value)
    }
}

impl<'a> LiteBus<'a> {
    #[track_caller]
    pub fn bind(value: Value<'a>) -> Self {
        Self {
            req: Decoupled::bind(value.field("req")),
            resp: Decoupled::bind(value.field("resp")),
        }
    }

    #[track_caller]
    pub fn addr(self) -> Value<'a> {
        self.req.bits.field("addr")
    }

    #[track_caller]
    pub fn wdata(self) -> Value<'a> {
        self.req.bits.field("wdata")
    }

    #[track_caller]
    pub fn wen(self) -> Value<'a> {
        self.req.bits.field("wen")
    }

    #[track_caller]
    pub fn wstrb(self) -> Value<'a> {
        self.req.bits.field("wstrb")
    }

    #[track_caller]
    pub fn req_user(self) -> Value<'a> {
        self.req.bits.field("user")
    }

    #[track_caller]
    pub fn req_id(self) -> Value<'a> {
        self.req.bits.field("id")
    }

    #[track_caller]
    pub fn resp_data(self) -> Value<'a> {
        self.resp.bits.field("data")
    }

    #[track_caller]
    pub fn resp_user(self) -> Value<'a> {
        self.resp.bits.field("user")
    }

    #[track_caller]
    pub fn resp_id(self) -> Value<'a> {
        self.resp.bits.field("id")
    }
}

#[track_caller]
pub fn copy_request_bits<'a>(dst: Value<'a>, src: Value<'a>, writable: bool) {
    for field in ["addr", "user", "id"] {
        dst.field(field).connect(src.field(field));
    }
    if writable {
        for field in ["wdata", "wen", "wstrb"] {
            dst.field(field).connect(src.field(field));
        }
    }
}

#[track_caller]
pub fn copy_response_bits<'a>(dst: Value<'a>, src: Value<'a>) {
    for field in ["data", "user", "id"] {
        dst.field(field).connect(src.field(field));
    }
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
    copy_request_bits(slave.req.bits, master.req.bits, writable);
    master.req.ready.connect(slave.req.ready);
    master.resp.valid.connect(slave.resp.valid);
    copy_response_bits(master.resp.bits, slave.resp.bits);
    slave.resp.ready.connect(master.resp.ready);
}
