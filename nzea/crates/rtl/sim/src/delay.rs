use nzea::{
    Circuit, Generator,
    Type::{Bool, Clock},
    interface, link, when,
};
use rtl_common::fabric::{LiteBus, LiteBusShape, LiteResponse};

interface! {
    pub struct LiteBusDelayIo(shape: LiteBusShape) {
        #[clock]
        clock: Input(Clock),
        #[reset(active_low)]
        reset_n: Input(Bool),
        in_bus: Input(LiteBus(shape)),
        out: Output(LiteBus(shape)),
    }
}

pub struct LiteBusDelay {
    pub shape: LiteBusShape,
    pub latency: u32,
}

impl Generator for LiteBusDelay {
    const NAME: &'static str = "LiteBusDelay";
    type Io<'a> = LiteBusDelayIo<'a>;

    fn parameters(&self) -> LiteBusShape {
        self.shape
    }

    fn validate_parameters(&self) {
        assert!(
            self.latency >= 1,
            "latency includes the device response cycle"
        );
    }

    fn definition_name(&self) -> std::borrow::Cow<'static, str> {
        format!("{}_latency{}", Self::NAME, self.latency).into()
    }

    #[nzea::named]
    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let input = io.out.resp;
        let output = io.in_bus.resp;
        io.out.req.connect(io.in_bus.req);

        let advance = input.ready;
        let mut valid = input.valid;
        let mut bits = input.bits;
        for stage in 1..self.latency {
            let stage_valid = c.reg_init(c.uint(0, 1));
            when!(advance => stage_valid.connect(valid));
            let load = if stage == 1 { input.fire() } else { advance };
            let stage_bits = LiteResponse::view(c.reg_enable(bits.value(), load));
            valid = stage_valid;
            bits = stage_bits;
        }
        advance.connect(!valid | output.ready);
        link! {
            output.valid := valid;
            output.bits := bits;
        }
    }
}
