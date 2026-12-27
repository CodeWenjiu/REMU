use super::bus::{LiteBus, connect_decoupled};
use nzea::{Decoupled, Domain, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BufferPolicy {
    Slice,
    Skid,
}

#[track_caller]
pub fn buffer_request<'a>(
    domain: Domain<'a>,
    name: &str,
    policy: BufferPolicy,
    flush: Option<Value<'a>>,
    input: Decoupled<'a>,
    output: Decoupled<'a>,
) {
    let c = domain.circuit();
    let zero = c.uint(0, 1);
    let one = c.uint(1, 1);
    let flushing = flush.unwrap_or(zero);
    match policy {
        BufferPolicy::Slice => {
            let valid = domain.reg_init(&format!("{name}Valid"), zero);
            let bits = domain.reg(name, input.bits.ty());
            let ready = !valid | output.ready;
            let out_valid = valid & !flushing;
            input.ready.connect(ready);
            output.valid.connect(out_valid);
            output.bits.connect(bits);
            let fire = input.valid & ready;
            c.when(flushing, || valid.connect(zero)).otherwise(|| {
                c.when(fire, || {
                    bits.connect(input.bits);
                    valid.connect(one);
                })
                .otherwise(|| {
                    c.when(out_valid & output.ready, || valid.connect(zero));
                });
            });
        }
        BufferPolicy::Skid => nzea::skid_in(domain, name, flushing, input, output),
    }
}

#[track_caller]
pub fn buffer_response<'a>(
    domain: Domain<'a>,
    name: &str,
    input: Decoupled<'a>,
    output: Decoupled<'a>,
) {
    let c = domain.circuit();
    let zero = c.uint(0, 1);
    let slot0 = domain.reg(&format!("{name}Slot0"), input.bits.ty());
    let slot1 = domain.reg(&format!("{name}Slot1"), input.bits.ty());
    let wr_ptr = domain.reg_init(&format!("{name}WrPtr"), zero);
    let rd_ptr = domain.reg_init(&format!("{name}RdPtr"), zero);
    let occupied = domain.reg_init(&format!("{name}Occupied"), zero);
    let full = domain.reg_init(&format!("{name}Full"), zero);

    let empty = !occupied;
    input.ready.connect(!full);
    let out_valid = occupied | input.valid;
    let out_bits = empty.mux(input.bits, rd_ptr.mux(slot1, slot0));
    output.valid.connect(out_valid);
    output.bits.connect(out_bits);
    let push = input.valid & !full;
    let pop = out_valid & output.ready;

    c.when(push, || {
        c.when(wr_ptr, || slot1.connect(input.bits))
            .otherwise(|| slot0.connect(input.bits));
        wr_ptr.connect(!wr_ptr);
    });
    c.when(pop, || rd_ptr.connect(!rd_ptr));
    let pair = full | (occupied & input.valid);
    occupied.connect(pair | ((occupied | input.valid) & !output.ready));
    full.connect(pair & !output.ready);
}

#[track_caller]
pub fn buffered_ro<'a>(
    domain: Domain<'a>,
    name: &str,
    policy: BufferPolicy,
    flush: Option<Value<'a>>,
    near: impl Into<LiteBus<'a>>,
    far: impl Into<LiteBus<'a>>,
) {
    let near: LiteBus<'a> = near.into();
    let far: LiteBus<'a> = far.into();
    buffer_request(domain, name, policy, flush, near.req, far.req);
    buffer_response(domain, &format!("{name}Resp"), far.resp, near.resp);
}

#[track_caller]
pub fn buffered_rw<'a>(
    domain: Domain<'a>,
    name: &str,
    policy: BufferPolicy,
    near: impl Into<LiteBus<'a>>,
    far: impl Into<LiteBus<'a>>,
) {
    let near: LiteBus<'a> = near.into();
    let far: LiteBus<'a> = far.into();
    buffer_request(domain, name, policy, None, near.req, far.req);
    connect_decoupled(near.resp, far.resp);
}
