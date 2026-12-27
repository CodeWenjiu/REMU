#![doc = include_str!("../README.md")]

mod arith;
mod decode;
mod decoupled;
mod fifo;
mod mux;

pub use arith::{prefix_add, prefix_lt, prefix_sub, sum_matches, sum_matches_grouped};
pub use decode::{BitPat, decode};
pub use decoupled::{Decoupled, decoupled, skid, skid_in};
pub use fifo::fifo;
pub use mux::{mux_1h, mux_case, mux_lookup, mux_tree};
pub use nzea_circt::{
    Circuit, Definition, Domain, Field, Instance, Memory, Port, ReadPort, Type, Value, When,
    WritePort,
};

pub trait Generator {
    const NAME: &'static str;

    fn ports(&self) -> Vec<Port<'static>>;
    fn architecture(&self, c: &Circuit);

    fn elaborate(&self) -> Circuit {
        let c = Circuit::with_ports(Self::NAME, &self.ports());
        self.architecture(&c);
        c
    }

    fn define<'a>(&self, parent: &'a Circuit) -> Definition<'a> {
        parent.define(Self::NAME, &self.ports(), |c| self.architecture(c))
    }
}

pub fn valid(bits: Type) -> Type {
    Type::Bundle(vec![
        Field::aligned("valid", Type::Bool),
        Field::aligned("bits", bits),
    ])
}

#[macro_export]
macro_rules! one_hot {
    ($vis:vis enum $name:ident { $($variant:ident),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(u32)]
        $vis enum $name { $($variant),+ }

        impl $name {
            $vis const WIDTH: u32 = [$(Self::$variant),+].len() as u32;

            $vis const fn lit(self) -> u64 {
                1u64 << (self as u32)
            }

            #[track_caller]
            $vis fn is_set(self, field: $crate::Value<'_>) -> $crate::Value<'_> {
                assert_eq!(field.ty(), $crate::Type::UInt(Self::WIDTH), "invalid one-hot field");
                field.bit(self as u32)
            }
        }
        const _: () = assert!($name::WIDTH <= u64::BITS, "one-hot literal exceeds u64");
    };
}

#[macro_export]
macro_rules! bundle {
    ($vis:vis struct $name:ident ($($param:ident: $ty:ty),* $(,)?) {
        $($field:ident $(as $port:literal)?: $data:expr),+ $(,)?
    }) => {
        #[derive(Clone, Copy)]
        $vis struct $name<'a> {
            $(pub $field: $crate::Value<'a>),+
        }

        impl<'a> $name<'a> {
            $vis fn ty($($param: $ty),*) -> $crate::Type {
                $crate::Type::Bundle(vec![$($crate::Field::aligned(
                    $crate::interface!(@name $field $(as $port)?), $data
                )),+])
            }

            #[track_caller]
            $vis fn bind(value: $crate::Value<'a>) -> Self {
                Self { $($field: value.field($crate::interface!(@name $field $(as $port)?))),+ }
            }
        }
    };
}

#[macro_export]
macro_rules! interface {
    (@name $field:ident as $port:literal) => { $port };
    (@name $field:ident) => { stringify!($field).trim_start_matches("r#") };
    ($vis:vis struct $name:ident ($($param:ident: $ty:ty),* $(,)?) {
        $($field:ident $(as $port:literal)?: $dir:ident($data:expr)),+ $(,)?
    }) => {
        #[derive(Clone, Copy)]
        $vis struct $name<'a> {
            $(pub $field: $crate::Value<'a>),+
        }

        impl<'a> $name<'a> {
            $vis fn ports($($param: $ty),*) -> Vec<$crate::Port<'static>> {
                vec![$($crate::Port::$dir($crate::interface!(@name $field $(as $port)?), $data)),+]
            }

            #[track_caller]
            $vis fn bind(module: &'a $crate::Circuit) -> Self {
                Self { $($field: module.signal($crate::interface!(@name $field $(as $port)?))),+ }
            }

            #[track_caller]
            $vis fn instance(instance: &$crate::Instance<'a>) -> Self {
                Self { $($field: instance.signal($crate::interface!(@name $field $(as $port)?))),+ }
            }
        }
    };
}
