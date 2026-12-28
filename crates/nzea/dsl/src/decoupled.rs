use crate::{Field, Type, Value, when};

pub fn decoupled(payload: Type) -> Type {
    Type::Bundle(vec![
        Field::aligned("valid", Type::Bool),
        Field::flipped("ready", Type::Bool),
        Field::aligned("bits", payload),
    ])
}

#[derive(Clone, Copy)]
pub struct Decoupled<'a, B = Value<'a>> {
    pub valid: Value<'a>,
    pub ready: Value<'a>,
    pub bits: B,
}

impl<'a> Decoupled<'a> {
    #[track_caller]
    pub fn bind(bus: Value<'a>) -> Self {
        bus.into()
    }
}

impl<'a, B: From<Value<'a>>> From<Value<'a>> for Decoupled<'a, B> {
    #[track_caller]
    fn from(bus: Value<'a>) -> Self {
        Self {
            valid: bus.field("valid"),
            ready: bus.field("ready"),
            bits: bus.field("bits").into(),
        }
    }
}

impl<'a, B> Decoupled<'a, B> {
    #[track_caller]
    pub fn fire(self) -> Value<'a> {
        self.valid & self.ready
    }

    pub fn untyped(self) -> Decoupled<'a>
    where
        B: Into<Value<'a>>,
    {
        Decoupled {
            valid: self.valid,
            ready: self.ready,
            bits: self.bits.into(),
        }
    }
}

#[track_caller]
pub fn skid(
    name: &str,
    clock: Value<'_>,
    reset: Value<'_>,
    flush: Value<'_>,
    input: Decoupled<'_>,
    output: Decoupled<'_>,
) {
    skid_in(
        clock.circuit().domain(clock, reset),
        name,
        flush,
        input,
        output,
    );
}

#[track_caller]
pub fn skid_in(
    domain: crate::Domain<'_>,
    name: &str,
    flush: Value<'_>,
    input: Decoupled<'_>,
    output: Decoupled<'_>,
) {
    let zero = input.valid.zero();
    let head_valid = domain.reg_init(&format!("{name}HeadValid"), zero);
    let tail_valid = domain.reg_init(&format!("{name}TailValid"), zero);
    let head = domain.reg(&format!("{name}Head"), input.bits.ty());
    let tail = domain.reg(&format!("{name}Tail"), input.bits.ty());

    input.ready.connect(!tail_valid);
    output.valid.connect(head_valid);
    output.bits.connect(head);
    when(!head_valid | output.ready, || {
        head.connect(tail_valid.mux(tail, input.bits))
    });
    when(!tail_valid, || tail.connect(input.bits));
    // Flush discards queued requests at the edge; a visible head can still transfer on that edge.
    head_valid.connect(!flush & (input.valid | (head_valid & !output.ready) | tail_valid));
    tail_valid.connect(!flush & !output.ready & (tail_valid | (input.valid & head_valid)));
}
