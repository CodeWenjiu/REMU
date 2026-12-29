use crate::{Field, Type, Value};
use std::ops::Deref;

#[derive(Clone, Copy)]
pub struct BundleView<'a, T>(Value<'a>, T);

impl<'a, T: From<Value<'a>>> From<Value<'a>> for BundleView<'a, T> {
    #[track_caller]
    fn from(value: Value<'a>) -> Self {
        Self(value, T::from(value))
    }
}

impl<T> Deref for BundleView<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.1
    }
}

impl<'a, T> BundleView<'a, T> {
    pub fn value(&self) -> Value<'a> {
        self.0
    }

    #[track_caller]
    pub fn connect(&self, source: Self) {
        self.0.connect(source.0);
    }
}

impl<'a, T> From<BundleView<'a, T>> for Value<'a> {
    fn from(view: BundleView<'a, T>) -> Self {
        view.0
    }
}

pub fn valid(bits: Type) -> Type {
    Type::Bundle(vec![
        Field::aligned("valid", Type::Bool),
        Field::aligned("bits", bits),
    ])
}

#[derive(Clone, Copy)]
pub struct Valid<'a, B = Value<'a>> {
    pub valid: Value<'a>,
    pub bits: B,
}

impl<'a> Valid<'a> {
    #[track_caller]
    pub fn bind(bus: Value<'a>) -> Self {
        bus.into()
    }
}

impl<'a, B: From<Value<'a>>> From<Value<'a>> for Valid<'a, B> {
    #[track_caller]
    fn from(bus: Value<'a>) -> Self {
        Self {
            valid: bus.field("valid"),
            bits: bus.field("bits").into(),
        }
    }
}
