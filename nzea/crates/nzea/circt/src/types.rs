use super::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Type {
    UInt(u32),
    SInt(u32),
    Bool,
    Clock,
    Reset,
    AsyncReset,
    Bundle(Vec<Field>),
    Vector(Box<Type>, u32),
}

impl Type {
    pub fn vector(self, count: u32) -> Self {
        Self::Vector(Box::new(self), count)
    }

    pub fn width(&self) -> u32 {
        match self {
            Self::UInt(w) | Self::SInt(w) => *w,
            Self::Bundle(fields) => fields
                .iter()
                .try_fold(0u32, |n, f| n.checked_add(f.ty.width()))
                .expect("bundle width overflow"),
            Self::Vector(ty, count) => ty
                .width()
                .checked_mul(*count)
                .expect("vector width overflow"),
            _ => 1,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub ty: Type,
    pub flip: bool,
}

impl Field {
    pub fn aligned(name: impl Into<String>, ty: Type) -> Self {
        Self {
            name: name.into(),
            ty,
            flip: false,
        }
    }

    pub fn flipped(name: impl Into<String>, ty: Type) -> Self {
        Self {
            name: name.into(),
            ty,
            flip: true,
        }
    }
}

pub enum UIntPort<'a> {
    Input(&'a str, u32),
    Output(&'a str, u32),
}

pub enum Port<'a> {
    Input(&'a str, Type),
    Output(&'a str, Type),
}

impl<'a> Port<'a> {
    pub(super) fn name(&self) -> &'a str {
        match self {
            Self::Input(name, _) | Self::Output(name, _) => name,
        }
    }

    pub(super) fn ty(&self) -> &Type {
        match self {
            Self::Input(_, ty) | Self::Output(_, ty) => ty,
        }
    }
}

impl Value<'_> {
    #[track_caller]
    pub fn field(self, name: &str) -> Self {
        self.optional_field(name)
            .unwrap_or_else(|| panic!("unknown field {name}"))
    }

    #[track_caller]
    pub fn optional_field(self, name: &str) -> Option<Self> {
        self.circuit.check(self);
        let index = super::native::field_index(self.raw, name)?;
        let raw = self.circuit.module.expr(
            self.circuit.current(),
            "firrtl.subfield",
            &[self.raw],
            &[("fieldIndex", index)],
        );
        Some(self.circuit.value(raw))
    }

    #[track_caller]
    pub fn index(self, index: u32) -> Self {
        self.circuit.check(self);
        assert!(
            (index as usize) < super::native::vector_len(self.raw),
            "invalid vector index {index}"
        );
        let raw = self.circuit.module.expr(
            self.circuit.current(),
            "firrtl.subindex",
            &[self.raw],
            &[("index", index)],
        );
        self.circuit.value(raw)
    }

    #[track_caller]
    pub fn at(self, index: Self) -> Self {
        self.circuit.check(self);
        self.circuit.check(index);
        assert!(
            super::native::vector_len(self.raw) > 0,
            "cannot index empty vector"
        );
        assert!(
            matches!(index.ty(), Type::UInt(_)),
            "index must be unsigned"
        );
        let raw = self.circuit.module.expr(
            self.circuit.current(),
            "firrtl.subaccess",
            &[self.raw, index.raw],
            &[],
        );
        self.circuit.value(raw)
    }
}
