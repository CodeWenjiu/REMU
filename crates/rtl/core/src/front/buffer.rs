use nzea::{Decoupled, Value, when};
use rtl_common::arith::{add_wrap, sub_wrap};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstructionBuffer {
    Coupled,
    Registered(u32),
    FallThrough(u32),
}

impl InstructionBuffer {
    pub const fn depth(self) -> u32 {
        match self {
            Self::Coupled => 0,
            Self::Registered(depth) | Self::FallThrough(depth) => depth,
        }
    }

    pub fn validate(self) -> Result<(), String> {
        if self != Self::Coupled {
            nzea_macro::require_power_of_two!("ibufDepth", self.depth(), 2);
        }
        Ok(())
    }
}

#[nzea::named]
pub(super) fn instructions<'a, T: Copy + Into<Value<'a>> + From<Value<'a>>>(
    buffer: InstructionBuffer,
    flush: Value<'a>,
    input: Decoupled<'a, T>,
    output: Decoupled<'a, impl Copy>,
) -> T {
    if buffer == InstructionBuffer::Coupled {
        input.ready.connect(output.ready);
        output.valid.connect(input.valid);
        return input.bits;
    }

    let depth = buffer.depth();
    let c = flush.circuit();
    let bits = depth.ilog2() + 1;
    let zero = c.uint(0, bits);
    let one = c.uint(1, 1);
    let count = c.reg_init(zero);
    // A full IBuf must keep ready low on a pop to break the decode-to-fetch ready path.
    input.ready.connect(!count.bit(bits - 1));
    let occupied = count.or_reduce();
    let flow = matches!(buffer, InstructionBuffer::FallThrough(_));
    let (push, pop) = if flow {
        output.valid.connect(occupied | input.valid);
        (
            input.fire() & (occupied | !output.ready),
            occupied & output.ready,
        )
    } else {
        output.valid.connect(occupied);
        (input.fire(), output.fire())
    };
    when! {
        flush => count.connect(zero),
        push & !pop => count.connect(add_wrap(count, one, bits)),
        pop & !push => count.connect(sub_wrap(count, one, bits)),
    }
    let head = ring("ibuf", depth, flush, input.bits.into(), push, pop);
    if flow {
        occupied.mux(head, input.bits.into()).into()
    } else {
        head.into()
    }
}

#[nzea::named]
pub(super) fn ring<'a>(
    name: &str,
    depth: u32,
    flush: Value<'a>,
    data: Value<'a>,
    push: Value<'a>,
    pop: Value<'a>,
) -> Value<'a> {
    assert!(depth >= 2 && depth.is_power_of_two());
    let c = flush.circuit();
    let bits = depth.ilog2();
    let _scope = c.name_scope(name);
    let entries = c.reg(data.ty().vector(depth));
    let zero = c.uint(0, bits);
    let head = c.reg_init(zero);
    let tail = c.reg_init(zero);
    for (ptr, step) in [(head, pop), (tail, push)] {
        when! {
            flush => ptr.connect(zero),
            step => ptr.connect(add_wrap(ptr, c.uint(1, 1), bits)),
        }
    }
    when!(push => entries.at(tail).connect(data));
    entries.at(head)
}
