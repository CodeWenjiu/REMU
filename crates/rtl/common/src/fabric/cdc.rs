use crate::fabric::LiteBus;
use nzea::{
    Circuit, Generator, Port,
    Type::{Bool, Clock},
    interface,
};

pub const NEAR_REQ_PAYLOAD: &str = "nearReqPayload";
pub const NEAR_REQ_TOGGLE: &str = "nearReqToggle";
pub const FAR_REQ_SYNC: &str = "farReqSync";
pub const FAR_REQ_HELD: &str = "farReqHeld";
pub const FAR_RESP_HELD: &str = "farRespHeld";
pub const FAR_RESP_TOGGLE: &str = "farRespToggle";
pub const NEAR_RESP_SYNC: &str = "nearRespSync";
pub const NEAR_RESP_HELD: &str = "nearRespHeld";

pub fn payload_edges(sync_stages: u32) -> u32 {
    sync_stages
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiteBusCdcParameter {
    pub addr_width: u32,
    pub data_width: u32,
    pub user_width: u32,
    pub id_width: u32,
    pub sync_stages: u32,
}

impl LiteBusCdcParameter {
    pub fn new(
        addr_width: u32,
        data_width: u32,
        user_width: u32,
        id_width: u32,
        sync_stages: u32,
    ) -> Self {
        let parameter = Self {
            addr_width,
            data_width,
            user_width,
            id_width,
            sync_stages,
        };
        parameter.validate();
        parameter
    }

    #[track_caller]
    fn validate(&self) {
        assert!(self.addr_width >= 1, "addr_width must be >= 1");
        assert!(self.data_width >= 1, "data_width must be >= 1");
        assert!(self.user_width >= 1, "user_width must be >= 1");
        assert!(self.id_width >= 1, "id_width must be >= 1");
        assert!(
            self.sync_stages >= 2,
            "a crossing synchronizes a level through at least 2 flops, got {}",
            self.sync_stages
        );
    }
}

interface! {
    pub struct LiteBusCdcIo(p: LiteBusCdcParameter) {
        near_clock as "nearClock": Input(Clock),
        near_reset_n as "nearResetN": Input(Bool),
        near: Input(crate::signals::lite_bus_with_data(
            p.addr_width,
            p.data_width,
            p.user_width,
            p.id_width,
            true,
        )),
        far_clock as "farClock": Input(Clock),
        far_reset_n as "farResetN": Input(Bool),
        far: Output(crate::signals::lite_bus_with_data(
            p.addr_width,
            p.data_width,
            p.user_width,
            p.id_width,
            true,
        )),
    }
}

pub struct LiteBusCdc(pub LiteBusCdcParameter);

impl Generator for LiteBusCdc {
    const NAME: &'static str = "LiteBusCdc";

    fn ports(&self) -> Vec<Port<'static>> {
        self.0.validate();
        LiteBusCdcIo::ports(self.0)
    }

    fn architecture(&self, c: &Circuit) {
        let p = self.0;
        p.validate();
        let io = LiteBusCdcIo::bind(c);
        let zero = c.uint(0, 1);
        let one = c.uint(1, 1);

        let near_domain = c.domain(io.near_clock, (!io.near_reset_n).as_async_reset());
        let far_domain = c.domain(io.far_clock, (!io.far_reset_n).as_async_reset());
        let near = LiteBus::bind(io.near);
        let far = LiteBus::bind(io.far);

        let near_req_payload = near_domain.reg(NEAR_REQ_PAYLOAD, near.req.bits.ty());
        let near_req_toggle = near_domain.reg_init(NEAR_REQ_TOGGLE, zero);
        let near_outstanding = near_domain.reg_init("nearOutstanding", zero);
        let near_resp_sync: Vec<_> = (0..p.sync_stages)
            .map(|index| near_domain.reg_init(&format!("{NEAR_RESP_SYNC}{index}"), zero))
            .collect();
        let near_resp_seen = near_domain.reg_init("nearRespSeen", zero);
        let near_resp_held = near_domain.reg(NEAR_RESP_HELD, near.resp.bits.ty());
        let near_resp_valid = near_domain.reg_init("nearRespValid", zero);

        let far_req_sync: Vec<_> = (0..p.sync_stages)
            .map(|index| far_domain.reg_init(&format!("{FAR_REQ_SYNC}{index}"), zero))
            .collect();
        let far_req_seen = far_domain.reg_init("farReqSeen", zero);
        let far_req_held = far_domain.reg(FAR_REQ_HELD, far.req.bits.ty());
        let far_req_pending = far_domain.reg_init("farReqPending", zero);
        let far_req_accepted = far_domain.reg_init("farReqAccepted", zero);
        let far_resp_held = far_domain.reg(FAR_RESP_HELD, far.resp.bits.ty());
        let far_resp_toggle = far_domain.reg_init(FAR_RESP_TOGGLE, zero);

        near.req.ready.connect(!near_outstanding & !near_resp_valid);
        let near_req_fire = near.req.valid & near.req.ready;
        c.when(near_req_fire, || {
            near_req_payload.connect(near.req.bits);
            near_req_toggle.connect(!near_req_toggle);
            near_outstanding.connect(one);
        });

        for (index, stage) in far_req_sync.iter().enumerate() {
            let source = if index == 0 {
                near_req_toggle
            } else {
                far_req_sync[index - 1]
            };
            stage.connect(source);
        }
        let far_req_last = *far_req_sync.last().unwrap();
        let far_req_changed = far_req_last.neq(far_req_seen);
        c.when(far_req_changed, || {
            far_req_held.connect(near_req_payload);
            far_req_seen.connect(far_req_last);
            far_req_pending.connect(one);
        });

        far.req.valid.connect(far_req_pending);
        far.req.bits.connect(far_req_held);
        far.resp.ready.connect(one);
        let far_req_fire = far.req.valid & far.req.ready;
        c.when(far_req_fire, || {
            far_req_pending.connect(zero);
            far_req_accepted.connect(one);
        });
        let far_resp_fire = far_req_accepted & far.resp.valid;
        c.when(far_resp_fire, || {
            far_resp_held.connect(far.resp.bits);
            far_resp_toggle.connect(!far_resp_toggle);
            far_req_accepted.connect(zero);
        });

        for (index, stage) in near_resp_sync.iter().enumerate() {
            let source = if index == 0 {
                far_resp_toggle
            } else {
                near_resp_sync[index - 1]
            };
            stage.connect(source);
        }
        let near_resp_last = *near_resp_sync.last().unwrap();
        let near_resp_changed = near_resp_last.neq(near_resp_seen);
        c.when(near_resp_changed, || {
            near_resp_held.connect(far_resp_held);
            near_resp_seen.connect(near_resp_last);
            near_resp_valid.connect(one);
            near_outstanding.connect(zero);
        });

        near.resp.valid.connect(near_resp_valid);
        near.resp.bits.connect(near_resp_held);
        let near_resp_fire = near.resp.valid & near.resp.ready;
        c.when(near_resp_fire, || near_resp_valid.connect(zero));
    }
}
