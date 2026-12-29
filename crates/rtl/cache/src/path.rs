use nzea::{
    Domain,
    Type::{Bool, UInt},
    Value, when,
};
use rtl_common::fabric::LiteRequest;

use super::config::CacheConfig;

pub(crate) struct QueueInput<'a> {
    pub valid: Value<'a>,
    pub req: nzea::BundleView<'a, LiteRequest<'a>>,
}

pub(crate) struct SliceIo<'a> {
    pub in_valid: Value<'a>,
    pub in_bits: Value<'a>,
    pub out_valid: Value<'a>,
    pub out_ready: Value<'a>,
    pub out_bits: Value<'a>,
}

pub(crate) struct Queue<'a> {
    pub head_valid: Value<'a>,
    pub head_req: nzea::BundleView<'a, LiteRequest<'a>>,
    pub tail_valid: Value<'a>,
    pub tail_req: nzea::BundleView<'a, LiteRequest<'a>>,
    pub stage_valid: Value<'a>,
    pub stage_rows: Vec<Value<'a>>,
    pub stage_vd: Vec<Value<'a>>,
    pub stage_req: nzea::BundleView<'a, LiteRequest<'a>>,
    pub stage_decided: Value<'a>,
}

impl<'a> Queue<'a> {
    #[nzea::named]
    pub(crate) fn new(
        domain: Domain<'a>,
        cfg: &CacheConfig,
        addr_width: u32,
        req_ty: nzea::Type,
    ) -> Self {
        let _scope = domain.circuit().name_scope("queue");
        let ways = cfg.ways;
        let row_width = cfg.row_width(addr_width);
        let zero = domain.circuit().uint(0, 1);
        let head_valid = domain.reg_init(zero);
        let head_req = LiteRequest::view(domain.reg(req_ty.clone()));
        let tail_valid = domain.reg_init(zero);
        let tail_req = LiteRequest::view(domain.reg(req_ty.clone()));
        let stage_valid = domain.reg_init_named("queueStageValid", zero);
        let stage_rows: Vec<Value<'a>> = (0..ways).map(|_| domain.reg(UInt(row_width))).collect();
        let stage_vd: Vec<Value<'a>> = (0..ways).map(|_| domain.reg(Bool)).collect();
        let stage_req = LiteRequest::view(domain.reg_named("queueStageReq", req_ty));
        let stage_decided = domain.reg_init(zero);
        Self {
            head_valid,
            head_req,
            tail_valid,
            tail_req,
            stage_valid,
            stage_rows,
            stage_vd,
            stage_req,
            stage_decided,
        }
    }

    pub(crate) fn stage_settling(&self) -> Value<'a> {
        self.stage_valid & !self.stage_decided
    }

    pub(crate) fn accept(&self, promote: Value<'a>) -> Value<'a> {
        !self.head_valid | !self.tail_valid | promote
    }

    pub(crate) fn advance(
        &self,
        promote: Value<'a>,
        slot_done: Value<'a>,
        input: QueueInput<'a>,
        rows: &[Value<'a>],
        vd: &[Value<'a>],
    ) {
        let in_valid = input.valid;
        let in_req = input.req;
        assert_eq!(rows.len(), self.stage_rows.len());
        assert_eq!(vd.len(), self.stage_vd.len());
        let zero = self.head_valid.zero();
        let one = self.head_valid.one();
        let accept_fire = in_valid & self.accept(promote);
        let head_from_tail = promote & self.tail_valid;
        let head_from_new = accept_fire & (!self.head_valid | (promote & !self.tail_valid));
        when! {
            head_from_tail => {
                self.head_valid.connect(one);
                self.head_req.connect(self.tail_req);
            }
            head_from_new => {
                self.head_valid.connect(one);
                self.head_req.connect(in_req);
            }
            promote => self.head_valid.connect(zero),
        }

        let tail_from_new = accept_fire & self.head_valid & (!promote | self.tail_valid);
        when! {
            tail_from_new => {
                self.tail_valid.connect(one);
                self.tail_req.connect(in_req);
            }
            promote & self.tail_valid => self.tail_valid.connect(zero),
        }

        when!(self.stage_settling() => self.stage_decided.connect(one));
        when! {
            promote => {
                self.stage_valid.connect(one);
                self.stage_decided.connect(zero);
                self.stage_req.connect(self.head_req);
                for w in 0..rows.len() {
                    self.stage_rows[w].connect(rows[w]);
                    self.stage_vd[w].connect(vd[w]);
                }
            }
            slot_done => self.stage_valid.connect(zero),
        }
    }
}

#[nzea::named]
pub(crate) fn buffer_slice<'a>(domain: Domain<'a>, io: SliceIo<'a>) -> Value<'a> {
    let in_valid = io.in_valid;
    let in_bits = io.in_bits;
    let out_valid = io.out_valid;
    let out_ready = io.out_ready;
    let out_bits = io.out_bits;
    let zero = in_valid.zero();
    let one = in_valid.one();
    let _scope = domain.circuit().name_scope("bottom_slice");
    let valid = domain.reg_init(zero);
    let bits = domain.reg(in_bits.ty());
    let ready = !valid | out_ready;
    out_valid.connect(valid);
    out_bits.connect(bits);
    let fire = in_valid & ready;
    when! {
        fire => {
            bits.connect(in_bits);
            valid.connect(one);
        }
        valid & out_ready => valid.connect(zero),
    }
    ready
}
