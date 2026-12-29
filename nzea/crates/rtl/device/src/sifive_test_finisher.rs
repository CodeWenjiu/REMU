use nzea::{
    Circuit, Generator,
    Type::{Bool, Clock},
    bundle, interface, when,
};
use rtl_common::fabric::{LiteBus, LiteBusShape};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SifiveTestFinisherParameter {
    pub width: u32,
    pub user_width: u32,
    pub id_width: u32,
}

impl SifiveTestFinisherParameter {
    pub fn new(width: u32, user_width: u32, id_width: u32) -> Self {
        let parameter = Self {
            width,
            user_width,
            id_width,
        };
        parameter.validate();
        parameter
    }

    #[track_caller]
    pub fn validate(&self) {
        assert!((1..=64).contains(&self.width), "width must be in 1..=64");
        assert!(self.user_width >= 1, "user_width must be >= 1");
        assert!(self.id_width >= 1, "id_width must be >= 1");
    }
}

bundle! {
    pub struct FinisherPins() {
        finished: Bool,
    }
}

interface! {
    pub struct SifiveTestFinisherIo(p: SifiveTestFinisherParameter) {
        #[clock]
        clock: Input(Clock),
        #[reset(active_low)]
        reset_n: Input(Bool),
        bus: Input(LiteBus(LiteBusShape::new(p.width, p.user_width, p.id_width, true))),
        boundary: Output(FinisherPins()),
    }
}

pub struct SifiveTestFinisher(pub SifiveTestFinisherParameter);

impl SifiveTestFinisher {
    pub fn new(width: u32, user_width: u32, id_width: u32) -> Self {
        Self(SifiveTestFinisherParameter::new(
            width, user_width, id_width,
        ))
    }
}

impl Generator for SifiveTestFinisher {
    const NAME: &'static str = "SifiveTestFinisher";
    type Io<'a> = SifiveTestFinisherIo<'a>;

    fn parameters(&self) -> SifiveTestFinisherParameter {
        self.0
    }

    fn validate_parameters(&self) {
        self.0.validate();
    }

    #[nzea::named]
    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let p = self.0;
        let domain = c.current_domain();
        let finished = domain.reg_init(c.uint(0, 1));
        let busy = domain.reg_init(c.uint(0, 1));
        let resp_user = domain.reg_init(c.uint(0, p.user_width));
        let resp_id = domain.reg_init(c.uint(0, p.id_width));

        let LiteBus { req, resp } = *io.bus;
        let ready = !busy;
        req.ready.connect(ready);
        resp.valid.connect(busy);
        resp.bits.data.connect(c.uint(0, p.width));
        resp.bits.user.connect(resp_user);
        resp.bits.id.connect(resp_id);
        io.boundary.finished.connect(finished);

        let req_fire = req.valid & ready;
        when!(req_fire => {
            resp_user.connect(req.bits.user);
            resp_id.connect(req.bits.id);
            busy.connect(c.uint(1, 1));
            when!(req.bits.wen() => finished.connect(c.uint(1, 1)));
        });
        when!(busy & resp.ready => busy.connect(c.uint(0, 1)));
    }
}
