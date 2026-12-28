use super::bus::{LiteBus, LiteBusShape};
use nzea::{Circuit, Generator, interface};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiteBusUserWiden {
    pub width: u32,
    pub narrow_user_width: u32,
    pub wide_user_width: u32,
    pub id_width: u32,
}

impl LiteBusUserWiden {
    #[track_caller]
    pub fn new(width: u32, narrow_user_width: u32, wide_user_width: u32, id_width: u32) -> Self {
        let adapter = Self {
            width,
            narrow_user_width,
            wide_user_width,
            id_width,
        };
        adapter.validate();
        adapter
    }

    #[track_caller]
    fn validate(&self) {
        let _ = LiteBusShape::new(self.width, self.narrow_user_width, self.id_width, true);
        let _ = LiteBusShape::new(self.width, self.wide_user_width, self.id_width, true);
        assert!(
            self.wide_user_width >= self.narrow_user_width,
            "wide user width must be >= narrow user width, got {} < {}",
            self.wide_user_width,
            self.narrow_user_width
        );
    }
}

interface! {
    pub struct LiteBusUserWidenIo(p: LiteBusUserWiden) {
        narrow: Input(LiteBusShape::new(p.width, p.narrow_user_width, p.id_width, true).ty()),
        wide: Output(LiteBusShape::new(p.width, p.wide_user_width, p.id_width, true).ty()),
    }
}

impl Generator for LiteBusUserWiden {
    const NAME: &'static str = "LiteBusUserWiden";
    type Io<'a> = LiteBusUserWidenIo<'a>;

    fn parameters(&self) -> LiteBusUserWiden {
        *self
    }

    fn validate_parameters(&self) {
        self.validate();
    }

    fn architecture<'a>(&self, _c: &'a Circuit, io: Self::Io<'a>) {
        let narrow = LiteBus::bind(io.narrow);
        let wide = LiteBus::bind(io.wide);

        wide.req.valid.connect(narrow.req.valid);
        narrow.req.ready.connect(wide.req.ready);
        wide.req.bits.field("addr").connect(narrow.addr());
        wide.req.bits.field("wdata").connect(narrow.wdata());
        wide.req.bits.field("wen").connect(narrow.wen());
        wide.req.bits.field("wstrb").connect(narrow.wstrb());
        let user = narrow.req_user();
        let padded = if self.narrow_user_width == self.wide_user_width {
            user
        } else {
            user.pad(self.wide_user_width)
        };
        wide.req.bits.field("user").connect(padded);
        wide.req.bits.field("id").connect(narrow.req_id());

        narrow.resp.valid.connect(wide.resp.valid);
        wide.resp.ready.connect(narrow.resp.ready);
        narrow.resp.bits.field("data").connect(wide.resp_data());
        let user = wide.resp_user();
        let narrowed = if self.narrow_user_width == self.wide_user_width {
            user
        } else {
            user.bits(self.narrow_user_width - 1, 0)
        };
        narrow.resp.bits.field("user").connect(narrowed);
        narrow.resp.bits.field("id").connect(wide.resp_id());
    }
}
