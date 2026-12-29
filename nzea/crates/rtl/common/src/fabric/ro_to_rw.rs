use super::bus::{LiteBus, LiteBusShape};
use nzea::{Circuit, Generator, interface};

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

interface! {
    pub struct LiteBusRoToRwIo(p: LiteBusRoToRw) {
        ro: Input(LiteBus(LiteBusShape::new(p.width, p.user_width, p.id_width, false))),
        rw: Output(LiteBus(LiteBusShape::new(p.width, p.user_width, p.id_width, true))),
    }
}

impl Generator for LiteBusRoToRw {
    const NAME: &'static str = "LiteBusROToRW";
    type Io<'a> = LiteBusRoToRwIo<'a>;

    fn parameters(&self) -> LiteBusRoToRw {
        *self
    }

    fn validate_parameters(&self) {
        self.validate();
    }

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let ro = io.ro;
        let rw = io.rw;

        rw.req.valid.connect(ro.req.valid);
        ro.req.ready.connect(rw.req.ready);
        rw.req.bits.addr.connect(ro.addr());
        rw.req.bits.wdata().connect(c.uint(0, self.width));
        rw.req.bits.wen().connect(c.uint(0, 1));
        rw.req.bits.wstrb().connect(c.uint(0, self.width / 8));
        rw.req.bits.user.connect(ro.req_user());
        rw.req.bits.id.connect(ro.req_id());

        ro.resp.valid.connect(rw.resp.valid);
        rw.resp.ready.connect(ro.resp.ready);
        ro.resp.bits.data.connect(rw.resp_data());
        ro.resp.bits.user.connect(rw.resp_user());
        ro.resp.bits.id.connect(rw.resp_id());
    }
}
