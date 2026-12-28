use nzea::{Domain, EnumValue, Type::UInt, Value, hw_enum, mux_tree, when};

use self::RefillState::*;
use super::CacheBackendInputs;
use crate::config::{CacheParameter, log2_ceil};
use crate::lookup::concat_low_first;

hw_enum! {
    #[width(3)]
    enum RefillState { Idle, Run, Finish, Settle }
}

pub(super) struct RefillStart<'a> {
    pub valid: Value<'a>,
    pub addr: Value<'a>,
    pub cacheable: Value<'a>,
}

pub(super) struct RefillEngine<'a> {
    state: EnumValue<'a, RefillState>,
    pub addr: Value<'a>,
    uncached: Value<'a>,
    sent: Value<'a>,
    received: Value<'a>,
    total: Value<'a>,
    beats: Value<'a>,
    line_beats: u32,
    pub req_valid: Value<'a>,
    pub req_addr: Value<'a>,
    pub resp_ready: Value<'a>,
}

impl<'a> RefillEngine<'a> {
    pub(super) fn new(domain: Domain<'a>, parameter: &CacheParameter) -> Self {
        let c = domain.circuit();
        let line_beats = parameter.config.line_beats(parameter.data_width);
        let count_width = log2_ceil(line_beats + 1);
        let state = RefillState::reg_init(domain, "refillState", Idle);
        let addr = domain.reg_init("refillAddr", c.uint(0, parameter.addr_width));
        let uncached = domain.reg_init("refillUncached", c.uint(0, 1));
        let sent = domain.reg_init("refillSent", c.uint(0, count_width));
        let received = domain.reg_init("refillRecv", c.uint(0, count_width));
        let beats = domain.reg("refillBeat", UInt(parameter.data_width).vector(line_beats));

        let total = uncached.mux(
            c.uint(1, count_width),
            c.uint(line_beats as u64, count_width),
        );
        let depth = c.uint(line_beats.min(parameter.outstanding) as u64, count_width);
        let in_flight = (sent - received).bits(count_width - 1, 0);
        let running = state.is(Run);
        let req_valid = running & sent.lt(total) & in_flight.lt(depth);
        let word_bytes = parameter.data_width / 8;
        let offsets: Vec<_> = (0..line_beats)
            .map(|i| c.uint((i * word_bytes) as u64, parameter.addr_width))
            .collect();
        let req_addr = (addr + mux_tree(sent, &offsets)).bits(parameter.addr_width - 1, 0);
        Self {
            state,
            addr,
            uncached,
            sent,
            received,
            total,
            beats,
            line_beats,
            req_valid,
            req_addr,
            resp_ready: running,
        }
    }

    pub(super) fn busy(&self) -> Value<'a> {
        !self.state.is(Idle)
    }

    pub(super) fn installing(&self) -> Value<'a> {
        self.state.is(Finish)
    }

    pub(super) fn line(&self) -> Value<'a> {
        concat_low_first((0..self.line_beats).map(|i| self.beats.index(i)))
    }

    pub(super) fn word(&self, beat: Value<'a>) -> Value<'a> {
        self.beats.at(beat)
    }

    pub(super) fn word_ready(&self, cacheable: Value<'a>, beat: Value<'a>) -> Value<'a> {
        let received = self.received.gt(beat.pad(self.received.width()));
        received & (!cacheable | self.state.is(Idle))
    }

    pub(super) fn advance(&self, start: &RefillStart<'a>, inp: &CacheBackendInputs<'a>) {
        let state = self.state;
        let begin = state.is(Idle) & start.valid;
        let send = self.req_valid & inp.bottom_req_ready;
        let recv = self.resp_ready & inp.bottom_resp_valid;
        let done = self.sent.eq(self.total) & self.received.eq(self.total);

        let next = state.select(|s| match s {
            Idle => state.next_if(start.valid, Run),
            Run => state.next_if(done, Finish),
            Finish => state.variant(Settle),
            Settle => state.variant(Idle),
        });
        state.connect(next);

        let width = self.sent.width();
        let zero = self.sent.zero();
        let one = self.sent.one();
        when(begin, || {
            self.addr.connect(start.addr);
            self.uncached.connect(!start.cacheable);
            self.sent.connect(zero);
            self.received.connect(zero);
        });
        when(send, || {
            self.sent.connect((self.sent + one).bits(width - 1, 0));
        });
        when(recv, || {
            self.received
                .connect((self.received + one).bits(width - 1, 0));
        });

        let index_width = log2_ceil(self.line_beats).max(1);
        let index = self.received.bits(index_width - 1, 0);
        let in_bounds = self.received.lt_uint(self.line_beats.into());
        when(recv & in_bounds, || {
            self.beats.at(index).connect(inp.bottom_resp_data);
        });
    }
}
