use crate::{Decoupled, Domain, Value, when};

#[track_caller]
#[crate::named]
pub fn fifo(
    domain: Domain<'_>,
    depth: u32,
    flush: Value<'_>,
    input: Decoupled<'_>,
    output: Decoupled<'_>,
) {
    assert!(depth > 0, "FIFO depth must be positive");
    let c = domain.circuit();
    let width = u32::BITS - depth.leading_zeros();
    let zero = c.uint(0, width);
    let one = c.uint(1, 1);
    let count = domain.reg_init(zero);
    let head = domain.reg(input.bits.ty());
    let empty = count.eq(zero);
    let full = count.eq_uint(depth.into());
    let ready = !full | output.ready;
    let push = input.valid & ready;
    let pop = !empty & output.ready;
    input.ready.connect(ready);
    output.valid.connect(!empty);
    when! {
        flush => count.connect(zero),
        push & !pop => count.connect((count + one).bits(width - 1, 0)),
        pop & !push => count.connect((count - one).bits(width - 1, 0)),
    }

    if depth == 1 {
        when!(push => head.connect(input.bits));
        output.bits.connect(head);
        return;
    }

    // The head lives outside the RAM. At most depth-1 RAM slots are occupied, so the
    // read and write pointers cannot collide on simultaneous transfers, even when full.
    let bypass = empty | (pop & count.eq(one));
    let read = pop & !bypass;
    let write = push & !bypass;
    let addr_width = u32::BITS - (depth - 1).leading_zeros();
    let start = c.uint(0, addr_width);
    let last = c.uint((depth - 1).into(), addr_width);
    let raddr = domain.reg_init(start);
    let waddr = domain.reg_init(start);
    for (ptr, advance) in [(raddr, read), (waddr, write)] {
        when! {
            flush => ptr.connect(start),
            advance => {
                let next = (ptr + one).bits(addr_width - 1, 0);
                ptr.connect(ptr.eq(last).mux(start, next));
            }
        }
    }
    let ram = domain.sync_read_mem(&c.unique_signal_name("ram"), depth, input.bits.ty());
    let data = ram.reader.read(raddr, read);
    ram.writer.write(waddr, input.bits, write);
    let returning = domain.reg_init(c.uint(0, 1));
    returning.connect(read & !flush);
    // A disabled synchronous read has no hold guarantee. Save the response on a stall.
    when! {
        push & bypass => head.connect(input.bits),
        returning => head.connect(data),
    }
    output.bits.connect(returning.mux(data, head));
}
