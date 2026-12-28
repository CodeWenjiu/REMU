use crate::{Circuit, Type, Value};

#[derive(Clone, Copy)]
pub struct Domain<'a> {
    pub(crate) circuit: &'a Circuit,
    pub(crate) clock: Value<'a>,
    reset: Value<'a>,
}

impl Circuit {
    #[track_caller]
    pub fn domain<'a>(&'a self, clock: Value<'a>, reset: Value<'a>) -> Domain<'a> {
        self.check(clock);
        self.check(reset);
        assert_eq!(clock.ty(), Type::Clock, "register requires a clock");
        assert!(
            matches!(reset.ty(), Type::UInt(1) | Type::Reset | Type::AsyncReset),
            "invalid reset type {:?}",
            reset.ty()
        );
        Domain {
            circuit: self,
            clock,
            reset,
        }
    }
}

impl<'a> Domain<'a> {
    pub fn circuit(self) -> &'a Circuit {
        self.circuit
    }

    pub fn reset(self) -> Value<'a> {
        self.reset
    }

    #[track_caller]
    pub fn reg(self, name: &str, ty: Type) -> Value<'a> {
        self.circuit.reg(name, ty, self.clock)
    }

    #[track_caller]
    pub fn reg_enable(self, name: &str, data: Value<'_>, enable: Value<'_>) -> Value<'a> {
        self.circuit.check(data);
        self.circuit.check(enable);
        assert_eq!(
            enable.ty(),
            Type::UInt(1),
            "register enable requires a Bool"
        );
        let reg = self.reg(name, data.ty());
        self.circuit.when(enable, || reg.connect(data));
        reg
    }

    #[track_caller]
    pub fn reg_init(self, name: &str, initial: Value<'_>) -> Value<'a> {
        self.circuit.reg_init(name, self.clock, self.reset, initial)
    }
}
