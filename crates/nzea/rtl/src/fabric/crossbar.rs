use super::{
    address::{AddrRange, AddressMap, MasterPort, SlavePort},
    bus::{LiteBus, LiteBusShape},
    fifo::ShiftFifo,
};
use nzea::{
    Circuit, Generator, Instance, Port,
    Type::{Bool, Clock},
    Value, mux_1h,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiteBusCrossbar {
    pub map: AddressMap,
    pub width: u32,
    pub outstanding: u32,
}

impl LiteBusCrossbar {
    #[track_caller]
    pub fn new(map: AddressMap, width: u32, outstanding: u32) -> Self {
        let crossbar = Self {
            map,
            width,
            outstanding,
        };
        crossbar.validate();
        crossbar
    }

    #[track_caller]
    fn validate(&self) {
        self.map.validate();
        assert!(
            self.outstanding >= 1,
            "crossbar outstanding must be >= 1, got {}",
            self.outstanding
        );
        let _ = LiteBusShape::new(self.width, self.map.user_width(), self.map.id_width(), true);
        assert!(
            self.map
                .slaves
                .iter()
                .all(|slave| slave.outstanding <= self.outstanding),
            "a slave's outstanding must not exceed the crossbar's {}",
            self.outstanding
        );
    }
}

pub struct LiteBusCrossbarIo<'a> {
    pub clock: Value<'a>,
    pub reset_n: Value<'a>,
    pub ins: Value<'a>,
    pub outs: Value<'a>,
}

impl<'a> LiteBusCrossbarIo<'a> {
    #[track_caller]
    pub fn bind(c: &'a Circuit) -> Self {
        Self {
            clock: c.signal("clock"),
            reset_n: c.signal("resetN"),
            ins: c.signal("ins"),
            outs: c.signal("outs"),
        }
    }

    #[track_caller]
    pub fn instance(value: &Instance<'a>) -> Self {
        Self {
            clock: value.signal("clock"),
            reset_n: value.signal("resetN"),
            ins: value.signal("ins"),
            outs: value.signal("outs"),
        }
    }

    #[track_caller]
    pub fn input(&self, map: &AddressMap, name: &str) -> LiteBus<'a> {
        let index = u32::try_from(map.master_index(name)).expect("master index exceeds u32");
        LiteBus::bind(self.ins.index(index))
    }

    #[track_caller]
    pub fn output(&self, map: &AddressMap, name: &str) -> LiteBus<'a> {
        let index = u32::try_from(map.slave_index(name)).expect("slave index exceeds u32");
        LiteBus::bind(self.outs.index(index))
    }
}

impl Generator for LiteBusCrossbar {
    const NAME: &'static str = "LiteBusCrossbar";

    fn ports(&self) -> Vec<Port<'static>> {
        self.validate();
        let map = &self.map;
        let shape = LiteBusShape::new(self.width, map.user_width(), map.id_width(), true);
        let masters = u32::try_from(map.masters.len()).expect("master count exceeds u32");
        let slaves = u32::try_from(map.slaves.len()).expect("slave count exceeds u32");
        vec![
            Port::Input("clock", Clock),
            Port::Input("resetN", Bool),
            Port::Input("ins", shape.ty().vector(masters)),
            Port::Output("outs", shape.ty().vector(slaves)),
        ]
    }

    fn architecture(&self, c: &Circuit) {
        self.validate();
        let io = LiteBusCrossbarIo::bind(c);
        let domain = c.domain(io.clock, !io.reset_n);
        let zero = c.uint(0, 1);
        let one = c.uint(1, 1);
        let map = &self.map;
        let m = map.masters.len();
        let s = map.slaves.len();
        let width = self.width;
        let uw = map.user_width();
        let iw = map.id_width();
        let m_idx_width = usize::BITS - (m.max(2) - 1).leading_zeros();
        let depth = self.outstanding;
        let cnt_width = u32::BITS - depth.leading_zeros();
        let depth_count = c.uint(depth as u64, cnt_width);

        let master: Vec<LiteBus<'_>> = (0..m)
            .map(|index| LiteBus::bind(io.ins.index(index as u32)))
            .collect();
        let slave: Vec<LiteBus<'_>> = (0..s)
            .map(|index| LiteBus::bind(io.outs.index(index as u32)))
            .collect();

        let owns: Vec<ShiftFifo<'_>> = (0..s)
            .map(|index| ShiftFifo::new(domain, &format!("owns{index}"), depth, &[m_idx_width]))
            .collect();
        let rr: Vec<Value<'_>> = (0..s)
            .map(|index| domain.reg_init(&format!("rr{index}"), c.uint(0, m_idx_width)))
            .collect();
        let m_occ: Vec<Value<'_>> = (0..m)
            .map(|index| domain.reg_init(&format!("mOcc{index}"), c.uint(0, cnt_width)))
            .collect();
        let answers: Vec<ShiftFifo<'_>> = (0..m)
            .map(|index| {
                ShiftFifo::new(domain, &format!("answers{index}"), depth, &[width, uw, iw])
            })
            .collect();

        let hits: Vec<Vec<Value<'_>>> = (0..m)
            .map(|mm| {
                let addr = master[mm].addr();
                (0..s)
                    .map(|ss| {
                        if can_access(&map.masters[mm], &map.slaves[ss]) {
                            decode_hit(c, addr, map.slaves[ss].range, width)
                        } else {
                            zero
                        }
                    })
                    .collect()
            })
            .collect();
        let has_hit: Vec<Value<'_>> = hits.iter().map(|row| or_all(row, zero)).collect();
        let master_full: Vec<Value<'_>> = m_occ.iter().map(|&occ| occ.eq(depth_count)).collect();
        let fetch_banks: Vec<usize> = (0..s)
            .filter(|&ss| !map.slaves[ss].kind.is_device())
            .collect();
        let can_switch: Vec<Value<'_>> = (0..m)
            .map(|mm| {
                if map.masters[mm].fetch {
                    m_occ[mm].eq(answers[mm].count())
                } else {
                    one
                }
            })
            .collect();

        let selected: Vec<Option<Vec<Value<'_>>>> = (0..m)
            .map(|mm| {
                if map.masters[mm].fetch && fetch_banks.len() > 1 {
                    Some(
                        (0..s)
                            .map(|ss| domain.reg_init(&format!("selected{mm}_{ss}"), zero))
                            .collect(),
                    )
                } else {
                    None
                }
            })
            .collect();
        let eligible: Vec<Vec<Value<'_>>> = (0..m)
            .map(|mm| {
                if let Some(sel) = &selected[mm] {
                    (0..s)
                        .map(|ss| hits[mm][ss] & (can_switch[mm] | sel[ss]))
                        .collect()
                } else {
                    hits[mm].clone()
                }
            })
            .collect();

        let sources: Vec<Vec<usize>> = (0..s)
            .map(|ss| {
                (0..m)
                    .filter(|&mm| can_access(&map.masters[mm], &map.slaves[ss]))
                    .collect()
            })
            .collect();
        let slave_wants: Vec<Value<'_>> = slave
            .iter()
            .zip(owns.iter())
            .map(|(bus, fifo)| bus.resp.valid & fifo.non_empty())
            .collect();
        let from_slave: Vec<Vec<Value<'_>>> = (0..m)
            .map(|mm| {
                let fetch = map.masters[mm].fetch;
                let wants: Vec<Value<'_>> = (0..s)
                    .map(|ss| {
                        if !sources[ss].contains(&mm) {
                            zero
                        } else if sources[ss].len() == 1 {
                            slave_wants[ss]
                        } else {
                            let owner = owns[ss].head(0).eq(c.uint(mm as u64, m_idx_width));
                            slave_wants[ss] & owner
                        }
                    })
                    .collect();
                if fetch { wants } else { lowest(&wants, zero) }
            })
            .collect();
        let resp_routed: Vec<Value<'_>> = (0..s)
            .map(|ss| {
                let column: Vec<Value<'_>> = (0..m).map(|mm| from_slave[mm][ss]).collect();
                or_all(&column, zero)
            })
            .collect();

        let cand: Vec<Vec<Value<'_>>> = (0..s)
            .map(|ss| {
                let slave_full = owns[ss].full();
                (0..m)
                    .map(|mm| {
                        master[mm].req.valid & eligible[mm][ss] & !slave_full & !master_full[mm]
                    })
                    .collect()
            })
            .collect();
        let grant_oh: Vec<Vec<Value<'_>>> = (0..s)
            .map(|ss| grants(c, &cand[ss], rr[ss], m_idx_width, zero))
            .collect();
        let grant_valid: Vec<Value<'_>> = grant_oh.iter().map(|row| or_all(row, zero)).collect();
        let grant_index: Vec<Value<'_>> = grant_oh
            .iter()
            .map(|row| index_oh(c, row, m_idx_width))
            .collect();
        let send: Vec<Value<'_>> = (0..s)
            .map(|ss| grant_valid[ss] & slave[ss].req.ready)
            .collect();

        let master_addr: Vec<Value<'_>> = master.iter().map(|bus| bus.addr()).collect();
        let master_wdata: Vec<Value<'_>> = master.iter().map(|bus| bus.wdata()).collect();
        let master_wen: Vec<Value<'_>> = master.iter().map(|bus| bus.wen()).collect();
        let master_wstrb: Vec<Value<'_>> = master.iter().map(|bus| bus.wstrb()).collect();
        let master_user: Vec<Value<'_>> = master.iter().map(|bus| bus.req_user()).collect();
        let master_id: Vec<Value<'_>> = master.iter().map(|bus| bus.req_id()).collect();
        for ss in 0..s {
            let out = slave[ss];
            out.req.valid.connect(grant_valid[ss]);
            if sources[ss].len() == 1 {
                let src = master[sources[ss][0]];
                out.req.bits.field("addr").connect(src.addr());
                out.req.bits.field("wdata").connect(src.wdata());
                out.req.bits.field("wen").connect(src.wen());
                out.req.bits.field("wstrb").connect(src.wstrb());
                out.req.bits.field("user").connect(src.req_user());
                out.req.bits.field("id").connect(src.req_id());
            } else {
                let select = bits_oh(&grant_oh[ss]);
                out.req
                    .bits
                    .field("addr")
                    .connect(mux_1h(c, select, &master_addr));
                out.req
                    .bits
                    .field("wdata")
                    .connect(mux_1h(c, select, &master_wdata));
                out.req
                    .bits
                    .field("wen")
                    .connect(mux_1h(c, select, &master_wen));
                out.req
                    .bits
                    .field("wstrb")
                    .connect(mux_1h(c, select, &master_wstrb));
                out.req
                    .bits
                    .field("user")
                    .connect(mux_1h(c, select, &master_user));
                out.req
                    .bits
                    .field("id")
                    .connect(mux_1h(c, select, &master_id));
            }
            let next_rr = (grant_index[ss] + c.uint(1, m_idx_width)).bits(m_idx_width - 1, 0);
            let last = c.uint((m - 1) as u64, m_idx_width);
            let wrapped = grant_index[ss]
                .eq(last)
                .mux(c.uint(0, m_idx_width), next_rr);
            c.when(send[ss], || rr[ss].connect(wrapped));
            owns[ss].update(send[ss], resp_routed[ss], &[grant_index[ss]]);
            out.resp.ready.connect(resp_routed[ss]);
        }

        let accepted: Vec<Value<'_>> = (0..m)
            .map(|mm| {
                let votes: Vec<Value<'_>> = (0..s)
                    .map(|ss| grant_oh[ss][mm] & slave[ss].req.ready)
                    .collect();
                or_all(&votes, zero)
            })
            .collect();
        let slave_data: Vec<Value<'_>> = slave.iter().map(|bus| bus.resp_data()).collect();
        let slave_user: Vec<Value<'_>> = slave.iter().map(|bus| bus.resp_user()).collect();
        let slave_id: Vec<Value<'_>> = slave.iter().map(|bus| bus.resp_id()).collect();

        for mm in 0..m {
            let fetch = map.masters[mm].fetch;
            let bus = master[mm];
            let arrived = or_all(&from_slave[mm], zero);
            let miss_ready = if fetch { can_switch[mm] } else { !arrived };
            let miss = bus.req.valid & !has_hit[mm] & !master_full[mm] & miss_ready;
            let granted = accepted[mm] | miss;
            bus.req.ready.connect(granted);
            if let Some(sel) = &selected[mm] {
                let fire = bus.req.valid & granted;
                for ss in 0..s {
                    c.when(fire, || sel[ss].connect(hits[mm][ss]));
                }
            }
            let out = bus.resp;
            let fifo = &answers[mm];
            let head = fifo.non_empty();
            let out_valid = if fetch { head | arrived } else { head };
            out.valid.connect(out_valid);
            let pop = head & out.ready;
            let push = if fetch {
                miss | (arrived & (head | !out.ready))
            } else {
                miss | arrived
            };
            let one_count = c.uint(1, cnt_width);
            let zero_count = c.uint(0, cnt_width);
            let added = granted.mux(one_count, zero_count);
            let removed = (out_valid & out.ready).mux(one_count, zero_count);
            let grown = (m_occ[mm] + added).bits(cnt_width - 1, 0);
            let next_occ = (grown - removed).bits(cnt_width - 1, 0);
            m_occ[mm].connect(next_occ);

            let select = bits_oh(&from_slave[mm]);
            let chosen_data = mux_1h(c, select, &slave_data);
            let chosen_user = mux_1h(c, select, &slave_user);
            let chosen_id = mux_1h(c, select, &slave_id);
            let push_data = arrived.mux(chosen_data, c.uint(0, width));
            let push_user = arrived.mux(chosen_user, bus.req_user());
            let push_id = arrived.mux(chosen_id, bus.req_id());
            fifo.update(push, pop, &[push_data, push_user, push_id]);

            let (live_data, live_user, live_id) = if fetch && fetch_banks.len() == 1 {
                let bank = slave[fetch_banks[0]];
                (bank.resp_data(), bank.resp_user(), bank.resp_id())
            } else {
                (push_data, push_user, push_id)
            };
            let out_data = if fetch {
                head.mux(fifo.head(0), live_data)
            } else {
                fifo.head(0)
            };
            let out_user = if fetch {
                head.mux(fifo.head(1), live_user)
            } else {
                fifo.head(1)
            };
            let out_id = if fetch {
                head.mux(fifo.head(2), live_id)
            } else {
                fifo.head(2)
            };
            out.bits.field("data").connect(out_data);
            out.bits.field("user").connect(out_user);
            out.bits.field("id").connect(out_id);
        }
    }
}

fn can_access(master: &MasterPort, slave: &SlavePort) -> bool {
    !master.fetch || !slave.kind.is_device()
}

fn decode_hit<'a>(c: &'a Circuit, addr: Value<'a>, range: AddrRange, width: u32) -> Value<'a> {
    let limit = 1u128 << width;
    let base = range.base() as u128;
    let end = range.end_exclusive();
    if base >= limit {
        return c.uint(0, 1);
    }
    let high = end.min(limit);
    let lower = if base == 0 {
        None
    } else {
        Some(addr.geq(c.uint(base as u64, width)))
    };
    let upper = if high == limit {
        None
    } else {
        Some(addr.lt(c.uint(high as u64, width)))
    };
    match (lower, upper) {
        (Some(a), Some(b)) => a & b,
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => c.uint(1, 1),
    }
}

fn or_all<'a>(values: &[Value<'a>], zero: Value<'a>) -> Value<'a> {
    values.iter().copied().reduce(|a, b| a | b).unwrap_or(zero)
}

fn lowest<'a>(cand: &[Value<'a>], zero: Value<'a>) -> Vec<Value<'a>> {
    let mut above = zero;
    cand.iter()
        .map(|&candidate| {
            let grant = candidate & !above;
            above = above | candidate;
            grant
        })
        .collect()
}

fn grants<'a>(
    c: &'a Circuit,
    cand: &[Value<'a>],
    ptr: Value<'a>,
    index_width: u32,
    zero: Value<'a>,
) -> Vec<Value<'a>> {
    let mut above = Vec::with_capacity(cand.len());
    let mut below = Vec::with_capacity(cand.len());
    for (index, &candidate) in cand.iter().enumerate() {
        let literal = c.uint(index as u64, index_width);
        above.push(candidate & literal.geq(ptr));
        below.push(candidate & literal.lt(ptr));
    }
    let any_above = or_all(&above, zero);
    let high = lowest(&above, zero);
    let low = lowest(&below, zero);
    high.into_iter()
        .zip(low)
        .map(|(a, b)| any_above.mux(a, b))
        .collect()
}

fn bits_oh<'a>(oh: &[Value<'a>]) -> Value<'a> {
    let (&last, rest) = oh.split_last().expect("one-hot vector must not be empty");
    rest.iter().rev().fold(last, |high, &bit| high.cat(bit))
}

fn index_oh<'a>(c: &'a Circuit, oh: &[Value<'a>], width: u32) -> Value<'a> {
    let select = bits_oh(oh);
    let values: Vec<Value<'a>> = (0..oh.len())
        .map(|index| c.uint(index as u64, width))
        .collect();
    mux_1h(c, select, &values)
}
