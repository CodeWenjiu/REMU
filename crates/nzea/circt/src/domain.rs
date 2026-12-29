use crate::{Circuit, Type, Value, sys};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ResetPolarity {
    ActiveHigh,
    ActiveLow,
}

#[derive(Clone, Copy)]
pub struct Domain<'a> {
    pub(crate) circuit: &'a Circuit,
    pub(crate) clock: Value<'a>,
    reset: Value<'a>,
    reset_n: Option<Value<'a>>,
}

pub(super) struct Frame {
    scope: sys::Block,
    clock: sys::Value,
    reset: sys::Value,
    reset_n: Option<sys::Value>,
}

#[must_use = "keep the guard alive for the duration of the clock domain"]
pub struct DomainGuard<'a> {
    circuit: &'a Circuit,
    slot: usize,
}

impl Drop for DomainGuard<'_> {
    fn drop(&mut self) {
        let mut domains = self.circuit.domains.borrow_mut();
        domains[self.slot] = None;
        while matches!(domains.last(), Some(None)) {
            domains.pop();
        }
    }
}

impl Circuit {
    #[track_caller]
    pub fn domain<'a>(&'a self, clock: Value<'a>, reset: Value<'a>) -> Domain<'a> {
        self.domain_with_polarity(clock, reset, ResetPolarity::ActiveHigh)
    }

    #[track_caller]
    pub fn domain_with_polarity<'a>(
        &'a self,
        clock: Value<'a>,
        reset: Value<'a>,
        polarity: ResetPolarity,
    ) -> Domain<'a> {
        self.check(clock);
        self.check(reset);
        assert_eq!(clock.ty(), Type::Clock, "register requires a clock");
        assert!(
            matches!(reset.ty(), Type::UInt(1) | Type::Reset | Type::AsyncReset),
            "invalid reset type {:?}",
            reset.ty()
        );
        let (reset, reset_n) = match polarity {
            ResetPolarity::ActiveHigh => (reset, None),
            ResetPolarity::ActiveLow => {
                assert_eq!(
                    reset.ty(),
                    Type::UInt(1),
                    "active-low reset requires a Bool"
                );
                (!reset, Some(reset))
            }
        };
        Domain {
            circuit: self,
            clock,
            reset,
            reset_n,
        }
    }

    #[track_caller]
    pub fn enter_domain(&self, domain: Domain<'_>) -> DomainGuard<'_> {
        self.check(domain.clock);
        self.check(domain.reset);
        let mut domains = self.domains.borrow_mut();
        let slot = domains.len();
        domains.push(Some(Frame {
            scope: self.current(),
            clock: domain.clock.raw,
            reset: domain.reset.raw,
            reset_n: domain.reset_n.map(|signal| signal.raw),
        }));
        DomainGuard {
            circuit: self,
            slot,
        }
    }

    #[track_caller]
    pub fn with_domain<T>(&self, domain: Domain<'_>, body: impl FnOnce() -> T) -> T {
        let _guard = self.enter_domain(domain);
        body()
    }

    #[track_caller]
    pub fn current_domain(&self) -> Domain<'_> {
        let domains = self.domains.borrow();
        let frame = domains
            .last()
            .and_then(Option::as_ref)
            .expect("no active clock domain");
        let signal = |raw| Value {
            circuit: self,
            raw,
            scope: frame.scope,
        };
        let clock = signal(frame.clock);
        self.check(clock);
        Domain {
            circuit: self,
            clock,
            reset: signal(frame.reset),
            reset_n: frame.reset_n.map(signal),
        }
    }
}

macro_rules! register {
    ($method:ident, $named:ident, $shape:expr, $($arg:ident: $ty:ty),+) => {
        impl Circuit {
            #[track_caller]
            pub fn $method(&self, $($arg: $ty),+) -> Value<'_> {
                self.current_domain().$method($($arg),+)
            }

            #[track_caller]
            pub fn $named(&self, name: &str, $($arg: $ty),+) -> Value<'_> {
                self.current_domain().$named(name, $($arg),+)
            }
        }

        impl<'a> Domain<'a> {
            #[track_caller]
            pub fn $method(self, $($arg: $ty),+) -> Value<'a> {
                self.$named(&self.unique_typed_name("reg", &$shape), $($arg),+)
            }
        }
    };
}

register!(reg, reg_named, ty, ty: Type);
register!(reg_init, reg_init_named, initial.ty(), initial: Value<'_>);
register!(reg_enable, reg_enable_named, data.ty(), data: Value<'_>, enable: Value<'_>);
register!(reg_next, reg_next_named, data.ty(), data: Value<'_>);
register!(reg_next_init, reg_next_init_named, initial.ty(), initial: Value<'_>, data: Value<'_>);

impl<'a> Domain<'a> {
    pub fn circuit(self) -> &'a Circuit {
        self.circuit
    }

    pub fn clock(self) -> Value<'a> {
        self.clock
    }

    pub fn reset(self) -> Value<'a> {
        self.reset
    }

    #[track_caller]
    pub fn reset_n(self) -> Value<'a> {
        self.circuit.check(self.reset);
        if let Some(reset_n) = self.reset_n {
            return reset_n;
        }
        assert_eq!(
            self.reset.ty(),
            Type::UInt(1),
            "active-low reset requires a Bool"
        );
        let mut domains = self.circuit.domains.borrow_mut();
        // An inversion built inside a conditional cannot escape to the enclosing domain.
        if let Some(Some(frame)) = domains.last_mut()
            && frame.reset == self.reset.raw
            && frame.scope == self.circuit.current()
        {
            let raw = *frame.reset_n.get_or_insert_with(|| (!self.reset).raw);
            return self.circuit.value(raw);
        }
        !self.reset
    }

    #[track_caller]
    pub fn connect(self, clock: Value<'a>, reset: Value<'a>, polarity: ResetPolarity) {
        self.circuit.check(clock);
        self.circuit.check(reset);
        self.circuit.check(self.clock);
        self.circuit.check(self.reset);
        assert_eq!(clock.ty(), Type::Clock, "expected a clock input");
        assert_eq!(reset.ty(), self.reset.ty(), "incompatible reset types");
        let source = match polarity {
            ResetPolarity::ActiveHigh => self.reset,
            ResetPolarity::ActiveLow => self.reset_n(),
        };
        clock.connect(self.clock);
        reset.connect(source);
    }

    #[track_caller]
    pub fn reg_named(self, name: &str, ty: Type) -> Value<'a> {
        self.circuit.reg_with_clock_named(name, ty, self.clock)
    }

    #[track_caller]
    pub fn reg_next_named(self, name: &str, data: Value<'_>) -> Value<'a> {
        self.circuit.check(data);
        let reg = self.reg_named(name, data.ty());
        reg.connect(data);
        reg
    }

    #[track_caller]
    pub fn reg_next_init_named(self, name: &str, initial: Value<'_>, data: Value<'_>) -> Value<'a> {
        self.circuit.check(data);
        let reg = self.reg_init_named(name, initial);
        reg.connect(data);
        reg
    }

    #[track_caller]
    pub fn reg_enable_named(self, name: &str, data: Value<'_>, enable: Value<'_>) -> Value<'a> {
        self.circuit.check(data);
        self.circuit.check(enable);
        assert_eq!(
            enable.ty(),
            Type::UInt(1),
            "register enable requires a Bool"
        );
        let reg = self.reg_named(name, data.ty());
        self.circuit.when(enable, || reg.connect(data));
        reg
    }

    #[track_caller]
    pub fn reg_init_named(self, name: &str, initial: Value<'_>) -> Value<'a> {
        let c = self.circuit;
        c.check(self.clock);
        c.check(self.reset);
        c.check(initial);
        let ty = initial.ty();
        c.reserve_signal(name, &ty);
        c.trace_internal(name, &ty);
        c.value(c.module.declare(
            c.current(),
            "firrtl.regreset",
            name,
            ty,
            &[self.clock.raw, self.reset.raw, initial.raw],
        ))
    }
}
