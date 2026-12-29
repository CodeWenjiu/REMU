use super::bus::{LiteBus, LiteBusPort, connect_decoupled};
use nzea::{Adapter, Decoupled, Domain, Endpoints, Value, when};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BufferPolicy {
    Slice,
    Skid,
}

#[derive(Clone, Copy)]
pub struct Buffer<'a> {
    policy: BufferPolicy,
    writable: bool,
    flush: Option<Value<'a>>,
}

impl<'a> Buffer<'a> {
    pub fn ro(policy: BufferPolicy) -> Self {
        Self {
            policy,
            writable: false,
            flush: None,
        }
    }

    pub fn rw(policy: BufferPolicy) -> Self {
        Self {
            policy,
            writable: true,
            flush: None,
        }
    }

    #[track_caller]
    pub fn flush_on(mut self, flush: Value<'a>) -> Self {
        assert!(!self.writable, "a writable buffer cannot discard requests");
        self.flush = Some(flush);
        self
    }

    #[track_caller]
    fn build(self, domain: Domain<'a>, near: LiteBus<'a>, far: LiteBus<'a>) {
        assert_eq!(
            near.req.bits.wdata.is_some(),
            self.writable,
            "wrong buffer access mode"
        );
        buffer_request(
            domain,
            self.policy,
            self.flush,
            near.req.untyped(),
            far.req.untyped(),
        );
        if self.writable {
            connect_decoupled(near.resp.untyped(), far.resp.untyped());
        } else {
            buffer_response(domain, far.resp.untyped(), near.resp.untyped());
        }
    }
}

impl<'a> Adapter<LiteBusPort<'a>> for Buffer<'a> {
    #[nzea::named]
    fn adapt(self, input: LiteBusPort<'a>, ends: &Endpoints<LiteBusPort<'a>>) -> LiteBusPort<'a> {
        let c = input.value().circuit();
        let _scope = c.name_scope_for(ends.target);
        let buffered = LiteBus::view(c.wire(input.value().ty()));
        self.build(c.current_domain(), *input, *buffered);
        buffered
    }

    fn connect(self, input: LiteBusPort<'a>, ends: &Endpoints<LiteBusPort<'a>>) {
        let c = input.value().circuit();
        let _scope = c.name_scope_for(ends.target);
        self.build(c.current_domain(), *input, *ends.target);
    }
}

#[track_caller]
#[nzea::named]
pub fn buffer_request<'a>(
    domain: Domain<'a>,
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
            let valid = domain.reg_init(zero);
            let bits = domain.reg(input.bits.ty());
            let ready = !valid | output.ready;
            let out_valid = valid & !flushing;
            input.ready.connect(ready);
            output.valid.connect(out_valid);
            output.bits.connect(bits);
            let fire = input.valid & ready;
            when! {
                flushing => valid.connect(zero),
                fire => {
                    bits.connect(input.bits);
                    valid.connect(one);
                }
                out_valid & output.ready => valid.connect(zero),
            }
        }
        BufferPolicy::Skid => nzea::skid_in(domain, flushing, input, output),
    }
}

#[track_caller]
#[nzea::named]
pub fn buffer_response<'a>(domain: Domain<'a>, input: Decoupled<'a>, output: Decoupled<'a>) {
    let c = domain.circuit();
    let zero = c.uint(0, 1);
    let slot0 = domain.reg(input.bits.ty());
    let slot1 = domain.reg(input.bits.ty());
    let wr_ptr = domain.reg_init(zero);
    let rd_ptr = domain.reg_init(zero);
    let occupied = domain.reg_init(zero);
    let full = domain.reg_init(zero);

    let empty = !occupied;
    input.ready.connect(!full);
    let out_valid = occupied | input.valid;
    let out_bits = empty.mux(input.bits, rd_ptr.mux(slot1, slot0));
    output.valid.connect(out_valid);
    output.bits.connect(out_bits);
    let push = input.valid & !full;
    let pop = out_valid & output.ready;

    when! {
        push => {
            when! {
                wr_ptr => slot1.connect(input.bits),
                _ => slot0.connect(input.bits),
            }
            wr_ptr.connect(!wr_ptr);
        }
    }
    when!(pop => rd_ptr.connect(!rd_ptr));
    let pair = full | (occupied & input.valid);
    occupied.connect(pair | ((occupied | input.valid) & !output.ready));
    full.connect(pair & !output.ready);
}

#[track_caller]
pub fn buffered_ro<'a>(
    domain: Domain<'a>,
    policy: BufferPolicy,
    flush: Option<Value<'a>>,
    near: impl Into<LiteBus<'a>>,
    far: impl Into<LiteBus<'a>>,
) {
    let far: LiteBus<'a> = far.into();
    let _scope = domain.circuit().name_scope_for(far.req);
    Buffer {
        flush,
        ..Buffer::ro(policy)
    }
    .build(domain, near.into(), far);
}

#[track_caller]
pub fn buffered_rw<'a>(
    domain: Domain<'a>,
    policy: BufferPolicy,
    near: impl Into<LiteBus<'a>>,
    far: impl Into<LiteBus<'a>>,
) {
    let far: LiteBus<'a> = far.into();
    let _scope = domain.circuit().name_scope_for(far.req);
    Buffer::rw(policy).build(domain, near.into(), far);
}
