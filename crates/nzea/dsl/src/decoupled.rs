use crate::{Circuit, Field, Type, Value};

pub fn decoupled(payload: Type) -> Type {
    Type::Bundle(vec![
        Field::aligned("valid", Type::Bool),
        Field::flipped("ready", Type::Bool),
        Field::aligned("bits", payload),
    ])
}

#[derive(Clone, Copy)]
pub struct Decoupled<'a> {
    pub valid: Value<'a>,
    pub ready: Value<'a>,
    pub bits: Value<'a>,
}

impl<'a> Decoupled<'a> {
    #[track_caller]
    pub fn bind(bus: Value<'a>) -> Self {
        Self {
            valid: bus.field("valid"),
            ready: bus.field("ready"),
            bits: bus.field("bits"),
        }
    }

    #[track_caller]
    pub fn fire(self) -> Value<'a> {
        self.valid & self.ready
    }
}

#[track_caller]
pub fn skid(
    c: &Circuit,
    name: &str,
    clock: Value<'_>,
    reset: Value<'_>,
    flush: Value<'_>,
    input: Decoupled<'_>,
    output: Decoupled<'_>,
) {
    skid_in(c.domain(clock, reset), name, flush, input, output);
}

#[track_caller]
pub fn skid_in(
    domain: crate::Domain<'_>,
    name: &str,
    flush: Value<'_>,
    input: Decoupled<'_>,
    output: Decoupled<'_>,
) {
    let c = domain.circuit();
    let zero = c.uint(0, 1);
    let head_valid = domain.reg_init(&format!("{name}HeadValid"), zero);
    let tail_valid = domain.reg_init(&format!("{name}TailValid"), zero);
    let head = domain.reg(&format!("{name}Head"), input.bits.ty());
    let tail = domain.reg(&format!("{name}Tail"), input.bits.ty());

    input.ready.connect(!tail_valid);
    output.valid.connect(head_valid);
    output.bits.connect(head);
    c.when(!head_valid | output.ready, || {
        head.connect(tail_valid.mux(tail, input.bits))
    });
    c.when(!tail_valid, || tail.connect(input.bits));
    // Flush discards queued requests at the edge; a visible head can still transfer on that edge.
    head_valid.connect(!flush & (input.valid | (head_valid & !output.ready) | tail_valid));
    tail_valid.connect(!flush & !output.ready & (tail_valid | (input.valid & head_valid)));
}
