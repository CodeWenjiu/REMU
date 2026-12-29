use nzea::{Value, link, when};
use rtl_common::{arith::add_wrap, fabric::LiteBusPort};

pub(super) const DEPTH: u32 = 4;
const INDEX_BITS: u32 = DEPTH.ilog2();

#[derive(Clone, Copy)]
pub(super) struct Word<'a> {
    pub pc: Value<'a>,
    pub inst: Value<'a>,
    pub valid: Value<'a>,
    pub accepted: Value<'a>,
}

pub(super) struct Requests<'a> {
    head: Value<'a>,
    tail: Value<'a>,
    pub advance: Value<'a>,
    pub space: Value<'a>,
    pub word: Word<'a>,
}

impl<'a> Requests<'a> {
    pub(super) fn track(&self, entries: Value<'a>, value: Value<'a>) -> Value<'a> {
        when!(self.advance => entries.at(self.tail).connect(value));
        entries.at(self.head)
    }
}

#[nzea::named]
pub(super) fn fetch<'a>(bus: LiteBusPort<'a>, pc: Value<'a>, restart: Value<'a>) -> Requests<'a> {
    let c = pc.circuit();
    let offset = (pc.width() / 8).ilog2();
    let epoch = c.reg_init(c.uint(0, 4));
    let meta_pc = c.reg(pc.ty().vector(DEPTH));
    let head = c.reg_init(c.uint(0, INDEX_BITS));
    let tail = c.reg_init(c.uint(0, INDEX_BITS));
    let full = c.reg_init(c.uint(0, 1));
    link! {
        bus.req.bits.addr := pc.bits(pc.width() - 1, offset).cat(c.uint(0, offset));
        bus.req.bits.user := epoch;
        bus.req.bits.id := c.uint(0, 1);
    }
    let advance = bus.req.fire().node("advance");
    let current = bus.resp.bits.user.eq(epoch);
    let valid = bus.resp.valid & current;
    let accepted = bus.resp.fire() & current & !restart;
    let one = full.one();
    let next_tail = add_wrap(tail, one, INDEX_BITS);
    when!(advance => {
        meta_pc.at(tail).connect(pc);
        tail.connect(next_tail);
    });
    when!(accepted => head.connect(add_wrap(head, one, INDEX_BITS)));
    when! {
        restart | accepted => full.connect(full.zero()),
        advance => full.connect(next_tail.eq(head)),
    }
    when!(restart => {
        epoch.connect(add_wrap(epoch, one, epoch.width()));
        head.connect(head.zero());
        tail.connect(tail.zero());
    });

    let pc = meta_pc.at(head);
    let data = bus.resp.bits.data;
    let inst = if data.width() == 64 {
        pc.bit(2).mux(data.bits(63, 32), data.bits(31, 0))
    } else {
        data
    };
    Requests {
        head,
        tail,
        advance,
        space: !full,
        word: Word {
            pc,
            inst,
            valid,
            accepted,
        },
    }
}
