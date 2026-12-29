use std::marker::PhantomData;

use crate::{Domain, Type, Value, mux_1h, mux_lookup, mux_tree};

pub trait HwEnum: Copy + 'static {
    const NAME: &'static str;
    const ENCODING: &'static [(&'static str, u64)];
    const WIDTH: u32;
    const VARIANTS: &'static [Self];
    const ONE_HOT: bool;

    fn lit(self) -> u64;
}

#[derive(Clone, Copy)]
pub struct EnumValue<'a, E>(Value<'a>, PhantomData<E>);

impl<'a, E: HwEnum> EnumValue<'a, E> {
    #[track_caller]
    pub fn bind(value: Value<'a>) -> Self {
        Self::bind_named(value, None)
    }

    #[track_caller]
    pub fn reg_init(domain: Domain<'a>, initial: E) -> Self {
        Self::reg_init_named(domain, &domain.unique_signal_name("reg"), initial)
    }

    #[track_caller]
    pub fn reg_init_named(domain: Domain<'a>, name: &str, initial: E) -> Self {
        let init = domain.circuit().uint(initial.lit(), E::WIDTH);
        Self::bind_named(domain.reg_init_named(name, init), Some(name))
    }

    #[track_caller]
    fn bind_named(value: Value<'a>, register: Option<&str>) -> Self {
        assert_eq!(
            value.ty(),
            Type::UInt(E::WIDTH),
            "enum width or type mismatch"
        );
        value
            .circuit()
            .trace_enum(E::NAME, E::WIDTH, E::ENCODING, register);
        Self(value, PhantomData)
    }

    pub fn value(self) -> Value<'a> {
        self.0
    }

    #[track_caller]
    pub fn is(self, variant: E) -> Value<'a> {
        self.0.eq_uint(variant.lit())
    }

    #[track_caller]
    pub fn variant(self, variant: E) -> Self {
        Self(self.0.uint_like(variant.lit()), PhantomData)
    }

    #[track_caller]
    pub fn next_if(self, enable: Value<'a>, target: E) -> Self {
        Self(enable.mux(self.variant(target).0, self.0), PhantomData)
    }

    #[track_caller]
    pub fn connect(self, source: Self) {
        self.0.connect(source.0);
    }

    #[track_caller]
    pub fn select(self, mut branch: impl FnMut(E) -> Self) -> Self {
        Self(
            self.select_or(self.0, |variant| branch(variant).0),
            PhantomData,
        )
    }

    #[track_caller]
    pub fn select_or(
        self,
        default: Value<'a>,
        mut branch: impl FnMut(E) -> Value<'a>,
    ) -> Value<'a> {
        let key = self.0;
        let circuit = key.circuit();
        assert!(
            std::ptr::eq(circuit, default.circuit()),
            "foreign enum default"
        );
        let ty = default.ty();
        let mut values = Vec::with_capacity(E::VARIANTS.len());
        for &variant in E::VARIANTS {
            let value = branch(variant);
            assert!(
                std::ptr::eq(circuit, value.circuit()),
                "foreign enum branch"
            );
            assert_eq!(value.ty(), ty, "enum branch type mismatch");
            values.push(value);
        }

        if E::ONE_HOT && matches!(ty, Type::UInt(_)) {
            let previous = (key - key.one()).bits(E::WIDTH - 1, 0);
            let valid = key.or_reduce() & (key & previous).eq_uint(0);
            return valid.mux(mux_1h(key, &values), default);
        }

        let dense = E::VARIANTS
            .iter()
            .enumerate()
            .all(|(i, v)| v.lit() == i as u64);
        if !dense {
            let cases: Vec<_> = E::VARIANTS
                .iter()
                .zip(values)
                .map(|(v, value)| (key.uint_like(v.lit()), value))
                .collect();
            return mux_lookup(key, default, &cases);
        }

        let size = values.len().next_power_of_two();
        values.resize(size, default);
        let selected = mux_tree(key, &values);
        if E::WIDTH > size.ilog2() {
            key.lt_uint(size as u64).mux(selected, default)
        } else {
            selected
        }
    }
}

#[macro_export]
macro_rules! hw_enum {
    (#[one_hot] $vis:vis enum $name:ident { $($variant:ident),+ $(,)? }) => {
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
                Self::bind(field).value().bit(self as u32)
            }
        }
        const _: () = assert!($name::WIDTH <= u64::BITS, "one-hot literal exceeds u64");
        $crate::hw_enum!(@impl $vis enum $name { $($variant),+ } true);
    };
    ($(#[width($width:expr)])? $vis:vis enum $name:ident {
        $($variant:ident $(= $code:expr)?),+ $(,)?
    }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(u64)]
        $vis enum $name { $($variant $(= $code)?),+ }

        impl $name {
            $vis const WIDTH: u32 = {
                let required = u64::BITS - (1u64 $(| Self::$variant as u64)+).leading_zeros();
                $(let required = {
                    let width: u32 = $width;
                    assert!(width >= required, "enum encoding does not fit the declared width");
                    width
                };)?
                required
            };

            $vis const fn lit(self) -> u64 {
                self as u64
            }
        }
        const _: u32 = $name::WIDTH;
        $crate::hw_enum!(@impl $vis enum $name { $($variant),+ } false);
    };
    (@impl $vis:vis enum $name:ident { $($variant:ident),+ } $one_hot:literal) => {
        impl $crate::HwEnum for $name {
            const NAME: &'static str = stringify!($name);
            const ENCODING: &'static [(&'static str, u64)] = &[
                $((stringify!($variant), Self::$variant.lit())),+
            ];
            const WIDTH: u32 = Self::WIDTH;
            const VARIANTS: &'static [Self] = &[$(Self::$variant),+];
            const ONE_HOT: bool = $one_hot;

            fn lit(self) -> u64 {
                self.lit()
            }
        }

        impl $name {
            #[track_caller]
            $vis fn bind(value: $crate::Value<'_>) -> $crate::EnumValue<'_, Self> {
                $crate::EnumValue::bind(value)
            }

            #[track_caller]
            $vis fn reg_init<'a>(
                domain: $crate::Domain<'a>,
                initial: Self,
            ) -> $crate::EnumValue<'a, Self> {
                $crate::EnumValue::reg_init(domain, initial)
            }

            #[track_caller]
            $vis fn reg_init_named<'a>(
                domain: $crate::Domain<'a>,
                name: &str,
                initial: Self,
            ) -> $crate::EnumValue<'a, Self> {
                $crate::EnumValue::reg_init_named(domain, name, initial)
            }
        }
    };
}
