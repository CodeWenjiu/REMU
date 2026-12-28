use super::bus::{LiteBus, LiteBusShape};
use nzea::{Circuit, Generator, Instance, Port, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiteBusRoToRw {
    pub width: u32,
    pub user_width: u32,
    pub id_width: u32,
}

impl LiteBusRoToRw {
    #[track_caller]
    pub fn new(width: u32, user_width: u32, id_width: u32) -> Self {
        let adapter = Self {
            width,
            user_width,
            id_width,
        };
        adapter.validate();
        adapter
    }

    #[track_caller]
    fn validate(&self) {
        let _ = LiteBusShape::new(self.width, self.user_width, self.id_width, false);
        let _ = LiteBusShape::new(self.width, self.user_width, self.id_width, true);
    }
}

pub struct LiteBusRoToRwIo<'a> {
    pub ro: Value<'a>,
    pub rw: Value<'a>,
}

impl<'a> LiteBusRoToRwIo<'a> {
    #[track_caller]
    pub fn bind(c: &'a Circuit) -> Self {
        Self {
            ro: c.signal("ro"),
            rw: c.signal("rw"),
        }
    }

    #[track_caller]
    pub fn instance(value: &Instance<'a>) -> Self {
        Self {
            ro: value.signal("ro"),
            rw: value.signal("rw"),
        }
    }
}

impl Generator for LiteBusRoToRw {
    const NAME: &'static str = "LiteBusROToRW";

    fn ports(&self) -> Vec<Port<'static>> {
        self.validate();
        let ro = LiteBusShape::new(self.width, self.user_width, self.id_width, false).ty();
        let rw = LiteBusShape::new(self.width, self.user_width, self.id_width, true).ty();
        vec![Port::Input("ro", ro), Port::Output("rw", rw)]
    }

    fn architecture(&self, c: &Circuit) {
        self.validate();
        let io = LiteBusRoToRwIo::bind(c);
        let ro = LiteBus::bind(io.ro);
        let rw = LiteBus::bind(io.rw);

        rw.req.valid.connect(ro.req.valid);
        ro.req.ready.connect(rw.req.ready);
        rw.req.bits.field("addr").connect(ro.addr());
        rw.req.bits.field("wdata").connect(c.uint(0, self.width));
        rw.req.bits.field("wen").connect(c.uint(0, 1));
        rw.req
            .bits
            .field("wstrb")
            .connect(c.uint(0, self.width / 8));
        rw.req.bits.field("user").connect(ro.req_user());
        rw.req.bits.field("id").connect(ro.req_id());

        ro.resp.valid.connect(rw.resp.valid);
        rw.resp.ready.connect(ro.resp.ready);
        ro.resp.bits.field("data").connect(rw.resp_data());
        ro.resp.bits.field("user").connect(rw.resp_user());
        ro.resp.bits.field("id").connect(rw.resp_id());
    }
}
