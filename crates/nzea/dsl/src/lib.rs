#![doc = include_str!("../README.md")]

mod arith;
mod bundle;
mod decode;
mod decoupled;
mod fifo;
mod hw_enum;
mod mux;

pub use arith::{prefix_add, prefix_lt, prefix_sub, sum_matches, sum_matches_grouped};
pub use bundle::{BundleView, Valid, valid};
pub use decode::{BitPat, decode};
pub use decoupled::{Decoupled, decoupled, skid, skid_in};
pub use fifo::fifo;
pub use hw_enum::{EnumValue, HwEnum};
pub use mux::{mux_1h, mux_case, mux_lookup, mux_tree};
pub use nzea_circt::{
    Circuit, Definition, Domain, Field, Instance, Memory, Port, ReadPort, Type, Value, When,
    WritePort, when,
};

pub trait Interface<'a>: Sized {
    type Parameters;

    fn ports(parameters: Self::Parameters) -> Vec<Port<'static>>;
    fn bind(c: &'a Circuit) -> Self;
    fn instance(instance: &Instance<'a>) -> Self;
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
        self.architecture(&c, Self::Io::bind(&c));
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
            build(c, Self::Io::bind(c))
        })
    }

    fn instantiate<'a>(&self, parent: &'a Circuit, name: &str) -> Self::Io<'a> {
        Self::Io::instance(&parent.instance(name, &self.define(parent)))
    }
}

#[macro_export]
macro_rules! one_hot {
    ($($declaration:tt)*) => {
        $crate::hw_enum! { #[one_hot] $($declaration)* }
    };
}

#[doc(hidden)]
pub use nzea_syntax::__declare;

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
