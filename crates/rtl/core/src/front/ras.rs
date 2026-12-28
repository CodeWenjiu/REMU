use nzea::{
    Domain,
    Type::{Bool, UInt},
    Value,
};

pub(super) fn stack<'a>(
    domain: Domain<'a>,
    depth: u32,
    update: Value<'a>,
    clear: Value<'a>,
) -> (Value<'a>, Value<'a>) {
    let c = domain.circuit();
    let bits = update.field("bits");
    let link = bits.field("link");
    let pointer = depth.next_power_of_two().ilog2().max(1);
    let size = depth.ilog2() + 1;
    let first = c.uint(0, pointer);
    let last = c.uint(u64::from(depth - 1), pointer);
    let top = domain.reg_init("rasTop", first);
    let count = domain.reg_init("rasCount", c.uint(0, size));
    let entries = domain.reg("rasLinks", UInt(link.width() - 2).vector(depth));
    let valid = count.or_reduce();
    let push = update.field("valid") & bits.field("push");
    let pop = update.field("valid") & bits.field("pop") & valid;
    let one = c.uint(1, 1);
    let above = top.eq(last).mux(first, (top + one).bits(pointer - 1, 0));
    let below = top.eq(first).mux(last, (top - one).bits(pointer - 1, 0));
    let write = pop.mux(top, above);
    c.when(push, || {
        entries.at(write).connect(link.bits(link.width() - 1, 2));
        top.connect(write);
        c.when(!pop & count.neq(c.uint(u64::from(depth), size)), || {
            count.connect((count + one).bits(size - 1, 0));
        });
    })
    .elsewhen(pop, || {
        top.connect(below);
        count.connect((count - one).bits(size - 1, 0));
    });
    c.when(clear, || count.connect(c.uint(0, size)));
    (valid, entries.at(top).cat(c.uint(0, 2)))
}

pub(super) fn return_hit<'a>(
    domain: Domain<'a>,
    entries: u32,
    lookup_pc: Value<'a>,
    update_pc: Value<'a>,
    train: Value<'a>,
    reset_n: Value<'a>,
) -> Value<'a> {
    let c = domain.circuit();
    let n = entries.ilog2();
    let shift = 12.max(n + 2);
    let index = |pc: Value<'a>| pc.bits(n + 1, 2) ^ pc.bits(shift + n - 1, shift);
    let tag = |pc: Value<'a>| pc.bits(pc.width() - 1, n + 2);
    let tags = domain.reg("returnTags", tag(update_pc).ty().vector(entries));
    let valid = domain.reg("returnValid", Bool.vector(entries));
    let slot = index(lookup_pc);
    // Capture the old tag before a concurrent fill, independently of BTB admission.
    let hit = domain.reg_init("returnHit", c.uint(0, 1));
    hit.connect(valid.at(slot) & tags.at(slot).eq(tag(lookup_pc)));
    c.when(train, || {
        tags.at(index(update_pc)).connect(tag(update_pc));
        valid.at(index(update_pc)).connect(c.uint(1, 1));
    });
    c.when(!reset_n, || {
        for i in 0..entries {
            valid.index(i).connect(c.uint(0, 1));
        }
    });
    hit
}
