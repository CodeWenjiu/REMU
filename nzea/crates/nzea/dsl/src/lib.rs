#![doc = include_str!("../README.md")]

mod arith;
mod bundle;
mod decode;
mod decoupled;
mod fifo;
mod hw_enum;
mod link;
mod mux;

pub use arith::{prefix_add, prefix_lt, prefix_sub, sum_matches, sum_matches_grouped};
pub use bundle::{BundleView, Valid, valid};
pub use decode::{BitPat, decode};
pub use decoupled::{Decoupled, decoupled, skid, skid_in};
pub use fifo::fifo;
pub use hw_enum::{EnumValue, HwEnum};
pub use link::{Adapter, Endpoint, Endpoints, Link, Nexus};
pub use mux::{mux_1h, mux_case, mux_lookup, mux_tree};
pub use nzea_circt::{
    Circuit, Definition, Domain, DomainGuard, Field, Instance, Memory, NameScope, Port, ReadPort,
    ResetPolarity, Type, Value, When, WritePort, when,
};
pub use nzea_syntax::named;

pub struct DomainPorts<'a> {
    pub clock: Value<'a>,
    pub reset: Value<'a>,
    pub polarity: ResetPolarity,
}

pub trait Interface<'a>: Sized {
    type Parameters;

    fn ports(parameters: Self::Parameters) -> Vec<Port<'static>>;
    fn bind(c: &'a Circuit) -> Self;
    fn instance(instance: &Instance<'a>) -> Self;

    #[must_use = "keep the returned guard alive while building the module"]
    fn bind_in_domain(c: &'a Circuit) -> (Self, Option<DomainGuard<'a>>) {
        let io = Self::bind(c);
        let guard = io.domain().map(|domain| c.enter_domain(domain));
        (io, guard)
    }

    #[track_caller]
    fn instantiate_named(parent: &'a Circuit, name: &str, definition: &Definition<'_>) -> Self {
        let io = Self::instance(&parent.instance(name, definition));
        io.connect_domain(parent);
        io
    }

    fn domain_ports(&self) -> Option<DomainPorts<'a>> {
        None
    }

    fn domain(&self) -> Option<Domain<'a>> {
        let ports = self.domain_ports()?;
        Some(
            ports
                .clock
                .circuit()
                .domain_with_polarity(ports.clock, ports.reset, ports.polarity),
        )
    }

    #[track_caller]
    fn connect_domain(&self, parent: &'a Circuit) {
        if let Some(ports) = self.domain_ports() {
            parent
                .current_domain()
                .connect(ports.clock, ports.reset, ports.polarity);
        }
    }
}

pub trait Generator {
    const NAME: &'static str;
    type Io<'a>: Interface<'a>;

    fn parameters(&self) -> <Self::Io<'_> as Interface<'_>>::Parameters;
    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>);

    fn validate_parameters(&self) {}

    fn definition_name(&self) -> std::borrow::Cow<'static, str> {
        Self::NAME.into()
    }

    fn extra_ports(&self) -> Vec<Port<'static>> {
        Vec::new()
    }

    fn ports(&self) -> Vec<Port<'static>> {
        self.validate_parameters();
        let mut ports = Self::Io::ports(self.parameters());
        ports.extend(self.extra_ports());
        ports
    }

    fn elaborate(&self) -> Circuit {
        let c = Circuit::with_ports(&self.definition_name(), &self.ports());
        {
            let (io, _guard) = Self::Io::bind_in_domain(&c);
            self.architecture(&c, io);
        }
        c
    }

    fn define<'a>(&self, parent: &'a Circuit) -> Definition<'a> {
        self.define_with(parent, |c, io| self.architecture(c, io))
    }

    fn define_with<'a>(
        &self,
        parent: &'a Circuit,
        build: impl for<'b> FnOnce(&'b Circuit, Self::Io<'b>),
    ) -> Definition<'a> {
        parent.define(&self.definition_name(), &self.ports(), |c| {
            let (io, _guard) = Self::Io::bind_in_domain(c);
            build(c, io);
        })
    }

    #[track_caller]
    fn instantiate<'a>(&self, parent: &'a Circuit) -> Self::Io<'a> {
        let name = parent.unique_instance_name(&Self::NAME.to_ascii_lowercase());
        self.instantiate_named(parent, &name)
    }

    #[track_caller]
    fn instantiate_named<'a>(&self, parent: &'a Circuit, name: &str) -> Self::Io<'a> {
        Self::Io::instantiate_named(parent, name, &self.define(parent))
    }
}

#[macro_export]
macro_rules! when {
    (_ => $($rest:tt)*) => {
        compile_error!("when! requires a condition before the fallback")
    };
    ($cond:expr => $($rest:tt)+) => {{
        $crate::when!(@arm [$crate::when] $cond => $($rest)+);
    }};
    (@arm [$($call:tt)+] $cond:expr => $body:block $($rest:tt)*) => {
        $crate::when!(@next [$($call)+($cond, || $body)] $($rest)*)
    };
    (@arm [$($call:tt)+] $cond:expr => $body:expr $(, $($rest:tt)*)?) => {
        $crate::when!(@next [$($call)+($cond, || $body)] $(, $($rest)*)?)
    };
    (@next [$chain:expr] $(,)?) => { $chain };
    (@next [$chain:expr] $(,)? _ => $body:expr $(,)?) => {
        $chain.otherwise(|| $body)
    };
    (@next [$chain:expr] $(,)? _ => $($rest:tt)*) => {
        compile_error!("the fallback must be the last arm of when!")
    };
    (@next [$chain:expr] $(,)? $cond:expr => $($rest:tt)+) => {
        $crate::when!(@arm [$chain.elsewhen] $cond => $($rest)+)
    };
}

#[macro_export]
macro_rules! one_hot {
    ($($declaration:tt)*) => {
        $crate::hw_enum! { #[one_hot] $($declaration)* }
    };
}

#[doc(hidden)]
pub use nzea_syntax::{__declare, __link};

#[macro_export]
macro_rules! link {
    ($($links:tt)*) => {
        $crate::__link! { $crate $($links)* }
    };
}

#[macro_export]
macro_rules! bundle {
    ($($declaration:tt)*) => {
        $crate::__declare! { $crate bundle $($declaration)* }
    };
}

#[macro_export]
macro_rules! interface {
    ($($declaration:tt)*) => {
        $crate::__declare! { $crate interface $($declaration)* }
    };
}
