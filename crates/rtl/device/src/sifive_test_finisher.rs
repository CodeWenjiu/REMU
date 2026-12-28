use nzea::{
    Circuit, Decoupled, Generator,
    Type::{Bool, Clock},
    bundle, interface, when,
};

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
        clock: Input(Clock),
        reset_n: Input(Bool),
        bus: Input(rtl_common::signals::lite_bus(p.width, p.user_width, p.id_width, true)),
        boundary: Output(FinisherPins::ty()),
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

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let p = self.0;
        let domain = c.domain(io.clock, !io.reset_n);
        let finished = domain.reg_init("finished", c.uint(0, 1));
        let busy = domain.reg_init("busy", c.uint(0, 1));
        let resp_user = domain.reg_init("respUser", c.uint(0, p.user_width));
        let resp_id = domain.reg_init("respId", c.uint(0, p.id_width));

        let req = Decoupled::bind(io.bus.field("req"));
        let resp = Decoupled::bind(io.bus.field("resp"));
        let ready = !busy;
        req.ready.connect(ready);
        resp.valid.connect(busy);
        resp.bits.field("data").connect(c.uint(0, p.width));
        resp.bits.field("user").connect(resp_user);
        resp.bits.field("id").connect(resp_id);
        io.boundary.field("finished").connect(finished);

        let req_fire = req.valid & ready;
        when(req_fire, || {
            resp_user.connect(req.bits.field("user"));
            resp_id.connect(req.bits.field("id"));
            busy.connect(c.uint(1, 1));
            when(req.bits.field("wen"), || {
                finished.connect(c.uint(1, 1));
            });
        });
        when(busy & resp.ready, || {
            busy.connect(c.uint(0, 1));
        });
    }
}
