use super::{PeripheralBus, PeripheralBusIo, PeripheralBusParameter};
use nzea::{
    Circuit, Decoupled, Generator, Port,
    Type::{Bool, Clock},
    interface,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeripheralBridgeParameter {
    pub width: u32,
    pub user_width: u32,
    pub id_width: u32,
    pub clock_hz: u32,
    pub device_hz: u32,
    pub device_cycles: u32,
}

impl PeripheralBridgeParameter {
    pub fn new(
        width: u32,
        user_width: u32,
        id_width: u32,
        clock_hz: u32,
        device_hz: u32,
        device_cycles: u32,
    ) -> Self {
        let parameter = Self {
            width,
            user_width,
            id_width,
            clock_hz,
            device_hz,
            device_cycles,
        };
        parameter.validate();
        parameter
    }

    #[track_caller]
    pub fn validate(&self) {
        assert!(
            self.width >= 8 && self.width.is_multiple_of(8),
            "width must be a whole number of bytes and at least 8, got {}",
            self.width
        );
        assert!(self.user_width >= 1, "user_width must be >= 1");
        assert!(self.id_width >= 1, "id_width must be >= 1");
        assert!(self.clock_hz >= 1, "clock_hz must be >= 1");
        assert!(self.device_hz >= 1, "device_hz must be >= 1");
        assert!(
            self.clock_hz.is_multiple_of(self.device_hz),
            "device_hz {} must divide clock_hz {}",
            self.device_hz,
            self.clock_hz
        );
        assert!(self.device_cycles >= 1, "device_cycles must be >= 1");
    }

    fn bus_parameter(&self) -> PeripheralBusParameter {
        PeripheralBusParameter::new(
            self.width,
            self.user_width,
            self.id_width,
            self.clock_hz,
            self.device_hz,
            self.device_cycles,
        )
    }
}

interface! {
    pub struct PeripheralBridgeIo(p: PeripheralBridgeParameter) {
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        bus: Input(rtl_common::signals::lite_bus(p.width, p.user_width, p.id_width, true)),
    }
}

pub struct PeripheralBridge(pub PeripheralBridgeParameter);

impl PeripheralBridge {
    pub fn new(
        width: u32,
        user_width: u32,
        id_width: u32,
        clock_hz: u32,
        device_hz: u32,
        device_cycles: u32,
    ) -> Self {
        Self(PeripheralBridgeParameter::new(
            width,
            user_width,
            id_width,
            clock_hz,
            device_hz,
            device_cycles,
        ))
    }
}

impl Generator for PeripheralBridge {
    const NAME: &'static str = "PeripheralBridge";

    fn ports(&self) -> Vec<Port<'static>> {
        self.0.validate();
        PeripheralBridgeIo::ports(self.0)
    }

    fn architecture(&self, c: &Circuit) {
        self.0.validate();
        let io = PeripheralBridgeIo::bind(c);
        let bus = PeripheralBusIo::instance(
            &c.instance("bus", &PeripheralBus(self.0.bus_parameter()).define(c)),
        );
        bus.clock.connect(io.clock);
        bus.reset_n.connect(io.reset_n);

        let in_req = Decoupled::bind(io.bus.field("req"));
        let in_resp = Decoupled::bind(io.bus.field("resp"));
        let out_req = Decoupled::bind(bus.bus.field("req"));
        let out_resp = Decoupled::bind(bus.bus.field("resp"));
        out_req.valid.connect(in_req.valid);
        out_req.bits.connect(in_req.bits);
        in_req.ready.connect(out_req.ready);
        in_resp.valid.connect(out_resp.valid);
        in_resp.bits.connect(out_resp.bits);
        out_resp.ready.connect(in_resp.ready);
    }
}
