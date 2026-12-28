use super::{
    ADDR_WIDTH, BA_WIDTH, BEATS, BUS_DATA_WIDTH, BUS_ID_WIDTH, BUS_USER_WIDTH, DM_WORD_WIDTH,
    DQ_WIDTH, DQ_WORD_WIDTH, DQS_WIDTH, DQS_WORD_WIDTH, Ddr3Io, TAP_WIDTH,
};
use crate::ila;
use nzea::{Circuit, Decoupled, Domain, Type::UInt, Value, mux_case, mux_tree};
use rtl_common::arith::{add_wrap, ceil_log2, const_uint};

const STATE_BITS: u32 = 6;

const S_RESET: u64 = 0;
const S_CKE_WAIT: u64 = 1;
const S_CKE: u64 = 2;
const S_TXP: u64 = 3;
const S_MRS2: u64 = 4;
const S_MRS3: u64 = 5;
const S_MRS1: u64 = 6;
const S_MRS0: u64 = 7;
const S_DLL: u64 = 8;
const S_ZQ: u64 = 9;
const S_ZQ_WAIT: u64 = 10;
const S_ACT1: u64 = 11;
const S_ACT1_WAIT: u64 = 12;
const S_WR: u64 = 13;
const S_WR_TAIL: u64 = 14;
const S_PRE: u64 = 15;
const S_PRE_WAIT: u64 = 16;
const S_ACT2: u64 = 17;
const S_ACT2_WAIT: u64 = 18;
const S_RD: u64 = 19;
const S_ROUND: u64 = 20;
const S_REFRESH: u64 = 21;
const S_REFRESH_WAIT: u64 = 22;
const S_PRE_LEAD: u64 = 23;
const S_PRE_LEAD_WAIT: u64 = 24;
const S_BUS_IDLE: u64 = 25;
const S_BUS_PRE: u64 = 26;
const S_BUS_PRE_WAIT: u64 = 27;
const S_BUS_ACT: u64 = 28;
const S_BUS_ACT_WAIT: u64 = 29;
const S_BUS_WR: u64 = 30;
const S_BUS_WR_TAIL: u64 = 31;
const S_BUS_RD: u64 = 32;
const S_BUS_REF_PRE: u64 = 33;
const S_BUS_REF_PRE_WAIT: u64 = 34;
const S_BUS_REF: u64 = 35;
const S_BUS_REF_WAIT: u64 = 36;

const MR0: u64 = 0x0520;
const MR1: u64 = 0x0044;
const MR2: u64 = 0x0000;
const MR3: u64 = 0x0000;

const RESET_CYCLES: u32 = 40000;
const CKE_CYCLES: u32 = 100000;
const TXPR_CYCLES: u32 = 200;
const MRD_CYCLES: u32 = 2;
const DLLK_CYCLES: u32 = 275;
const ZQINIT_CYCLES: u32 = 350;
const TRCD_CYCLES: u32 = 4;
const WRITE_CYCLES: u32 = 7;
const WR_TAIL_CYCLES: u32 = 2;
const TRP_CYCLES: u32 = 4;
const TRFC_CYCLES: u32 = 60;
const REFRESH_INTERVAL_CYCLES: u32 = 1500;

const CAPTURE_FIRST: u32 = 5;
const CAPTURE_LAST: u32 = 17;
const FAIL_TAPS_WIDTH: u32 = 3 * (1u32 << TAP_WIDTH);

const CAL_BEATS: [u64; 8] = [
    0x1234, 0xedcb, 0x0f3c, 0xf0c3, 0x5a96, 0xa569, 0x2d4b, 0xd2b4,
];

const DQS_FLAT: [u32; 22] = [
    1, 1, 1, 1, 0, 0, 1, 0, 1, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

fn low_mask(width: u32) -> u64 {
    if width >= 64 {
        u64::MAX
    } else {
        (1u64 << width) - 1
    }
}

fn const_wide<'a>(c: &'a Circuit, value: u128, width: u32) -> Value<'a> {
    assert!((1..=128).contains(&width));
    if width <= 64 {
        return const_uint(c, value as u64, width);
    }
    let high_width = width - 64;
    let high = ((value >> 64) as u64) & low_mask(high_width);
    const_uint(c, high, high_width).cat(const_uint(c, value as u64, 64))
}

fn zero_wide<'a>(c: &'a Circuit, width: u32) -> Value<'a> {
    assert!(width >= 1);
    c.uint(0, width)
}

fn dqs_word(slots: &[u32; 4]) -> u64 {
    let mut word = 0u64;
    for lane in 0..DQS_WIDTH {
        for (k, &level) in slots.iter().enumerate() {
            word |= u64::from(level) << (4 * lane + k as u32);
        }
    }
    word
}

fn dqs_lane_word(flat: &[u32], lane: u32, stage: u32, shift: i32) -> u64 {
    let start = (4 + 4 * stage as i32 - shift) as usize;
    let mut word = 0u64;
    for k in 0..4u32 {
        let level = flat[start + k as usize];
        word |= u64::from(level) << (4 * lane + k);
    }
    word
}

fn dqs_word_at(flat: &[u32], stage: u32, shift: i32) -> u64 {
    let mut word = 0u64;
    for lane in 0..DQS_WIDTH {
        word |= dqs_lane_word(flat, lane, stage, shift);
    }
    word
}

fn cal_expected_word() -> u128 {
    CAL_BEATS
        .iter()
        .fold(0u128, |word, &beat| (word << 16) | u128::from(beat))
}

fn pair_node<'a>(c: &'a Circuit, value: Value<'a>, pins: u32) -> Value<'a> {
    let mut acc = value.bit(0);
    for pos in 1..(2 * pins) {
        let bit = if pos % 2 == 0 {
            value.bit(pos / 2)
        } else {
            c.uint(0, 1)
        };
        acc = bit.cat(acc);
    }
    acc
}

fn stepped<'a>(c: &'a Circuit, from: Value<'a>, delta: i32) -> Value<'a> {
    let values: Vec<Value<'a>> = (0..32)
        .map(|i| {
            let value = (i + delta).rem_euclid(32);
            c.uint(value as u64, TAP_WIDTH)
        })
        .collect();
    mux_tree(from, &values)
}

fn staged_dqs_word<'a>(c: &'a Circuit, write_shift: Value<'a>, stage: u32) -> Value<'a> {
    let nominal = const_uint(c, dqs_word_at(&DQS_FLAT, stage, 0), DQS_WORD_WIDTH);
    let later = const_uint(c, dqs_word_at(&DQS_FLAT, stage, 1), DQS_WORD_WIDTH);
    let earlier = const_uint(c, dqs_word_at(&DQS_FLAT, stage, -1), DQS_WORD_WIDTH);
    write_shift
        .eq(c.uint(2, 2))
        .mux(earlier, write_shift.eq(c.uint(1, 2)).mux(later, nominal))
}

fn word_bit<'a>(c: &'a Circuit, beat_words: &[Value<'a>], slots: [i32; 4], pos: u32) -> Value<'a> {
    let lane = pos / 4;
    let k = (pos % 4) as usize;
    if slots[k] < 0 {
        c.uint(0, 1)
    } else {
        beat_words[slots[k] as usize].bit(lane)
    }
}

fn word_node<'a>(c: &'a Circuit, beat_words: &[Value<'a>], slots: [i32; 4]) -> Value<'a> {
    let mut acc = word_bit(c, beat_words, slots, 0);
    for pos in 1..DQ_WORD_WIDTH {
        acc = word_bit(c, beat_words, slots, pos).cat(acc);
    }
    acc
}

fn dm_level<'a>(
    c: &'a Circuit,
    own_pattern: Value<'a>,
    bus_wstrb: Value<'a>,
    pin: u32,
    k: u32,
) -> Value<'a> {
    own_pattern.mux(c.uint(0, 1), !bus_wstrb.bit(2 * k + pin))
}

fn dm_bit<'a>(
    c: &'a Circuit,
    own_pattern: Value<'a>,
    bus_wstrb: Value<'a>,
    slots: [i32; 4],
    pos: u32,
) -> Value<'a> {
    let pin = pos / 4;
    let k = (pos % 4) as usize;
    if slots[k] < 0 {
        c.uint(0, 1)
    } else {
        dm_level(c, own_pattern, bus_wstrb, pin, slots[k] as u32)
    }
}

fn dm_word<'a>(
    c: &'a Circuit,
    own_pattern: Value<'a>,
    bus_wstrb: Value<'a>,
    slots: [i32; 4],
) -> Value<'a> {
    let mut acc = dm_bit(c, own_pattern, bus_wstrb, slots, 0);
    for pos in 1..DM_WORD_WIDTH {
        acc = dm_bit(c, own_pattern, bus_wstrb, slots, pos).cat(acc);
    }
    acc
}

fn sample_word<'a>(dq_in: Value<'a>) -> Value<'a> {
    let mut acc = dq_in.bit(0);
    for k in 1..DQ_WORD_WIDTH {
        let bit = dq_in.bit(4 * (k % DQ_WIDTH) + k / DQ_WIDTH);
        acc = bit.cat(acc);
    }
    acc
}

fn encode_matches<'a>(c: &'a Circuit, flags: &[Value<'a>], default: u64, width: u32) -> Value<'a> {
    let cases: Vec<_> = flags
        .iter()
        .enumerate()
        .map(|(k, &flag)| (flag, c.uint(k as u64, width)))
        .collect();
    mux_case(c.uint(default, width), &cases)
}

fn read_data<'a>(align_slice: Value<'a>) -> Value<'a> {
    let mut data = align_slice.bits(15, 0);
    for k in 1..8u32 {
        data = data.cat(align_slice.bits(16 * k + 15, 16 * k));
    }
    data
}

fn reg_next_false<'a>(
    c: &'a Circuit,
    domain: Domain<'a>,
    name: &str,
    source: Value<'a>,
) -> Value<'a> {
    let reg = domain.reg_init(name, c.uint(0, 1));
    reg.connect(source);
    reg
}

fn last_cycle<'a>(
    c: &'a Circuit,
    domain: Domain<'a>,
    state: Value<'a>,
    timer: Value<'a>,
    from: u64,
    cycles: u32,
) -> Value<'a> {
    assert!(cycles >= 2);
    let width = ceil_log2(cycles);
    let elapsed = timer.bits(width - 1, 0);
    let condition =
        state.eq(c.uint(from, STATE_BITS)) & elapsed.eq(c.uint(u64::from(cycles - 2), width));
    let reg = domain.reg_init(&format!("lastCycle{from}At{cycles}"), c.uint(0, 1));
    reg.connect(condition);
    reg
}

#[derive(Clone, Copy)]
struct Control<'a> {
    c: &'a Circuit,
    state: Value<'a>,
    timer: Value<'a>,
    command_n: Value<'a>,
    command_addr: Value<'a>,
    command_bank: Value<'a>,
    row_sel: Value<'a>,
    col_sel: Value<'a>,
    ba_sel: Value<'a>,
}

impl<'a> Control<'a> {
    fn drive(self, ras_cas_we_n: u64, address: Value<'a>, bank: Value<'a>) {
        self.command_n.connect(self.c.uint(ras_cas_we_n, 3));
        self.command_addr.connect(address);
        self.command_bank.connect(bank);
    }

    fn enter(self, next: u64) {
        let c = self.c;
        self.state.connect(c.uint(next, STATE_BITS));
        self.timer.connect(c.uint(0, 24));
        let zero_addr = c.uint(0, ADDR_WIDTH);
        let zero_bank = c.uint(0, BA_WIDTH);
        let all_banks = c.uint(0x0400, ADDR_WIDTH);
        match next {
            S_MRS2 => self.drive(0, c.uint(MR2, ADDR_WIDTH), c.uint(2, BA_WIDTH)),
            S_MRS3 => self.drive(0, c.uint(MR3, ADDR_WIDTH), c.uint(3, BA_WIDTH)),
            S_MRS1 => self.drive(0, c.uint(MR1, ADDR_WIDTH), c.uint(1, BA_WIDTH)),
            S_MRS0 => self.drive(0, c.uint(MR0, ADDR_WIDTH), zero_bank),
            S_REFRESH | S_BUS_REF => self.drive(1, zero_addr, zero_bank),
            S_PRE | S_PRE_LEAD | S_BUS_PRE | S_BUS_REF_PRE => self.drive(2, all_banks, zero_bank),
            S_ACT1 | S_ACT2 | S_BUS_ACT => self.drive(3, self.row_sel, self.ba_sel),
            S_WR | S_BUS_WR => self.drive(4, self.col_sel, self.ba_sel),
            S_RD | S_BUS_RD => self.drive(5, self.col_sel, self.ba_sel),
            S_ZQ => self.drive(6, all_banks, zero_bank),
            _ => self.drive(7, zero_addr, zero_bank),
        }
    }
}

pub(super) fn build(c: &Circuit) {
    let io = Ddr3Io::bind(c);
    let domain = c.domain(io.clock, (!io.reset_n).as_async_reset());

    let dq_out = io.dq_out;
    let dq_oe = io.dq_oe;
    let dqs_out = io.dqs_out;
    let dqs_oe = io.dqs_oe;
    let addr = io.addr;
    let ba = io.ba;
    let dm = io.dm;
    let ras_n = io.ras_n;
    let cas_n = io.cas_n;
    let we_n = io.we_n;
    let cke = io.cke;
    let odt = io.odt;
    let device_reset_n = io.device_reset_n;
    let dq_in = io.dq_in;
    let delay_tap = io.delay_tap;
    let calibrated_port = io.calibrated;
    let bus = io.bus;

    let req = Decoupled::bind(bus.field("req"));
    let resp = Decoupled::bind(bus.field("resp"));

    let dqs_idle = dqs_word(&[1, 1, 1, 1]);

    let state = domain.reg_init("state", c.uint(S_RESET, STATE_BITS));
    let timer = domain.reg_init("timer", c.uint(0, 24));
    let timer_plus_one = add_wrap(timer, c.uint(1, 24), 24).dont_touch("timerPlusOne");
    timer.connect(timer_plus_one);

    let read_state = state.eq(c.uint(S_RD, STATE_BITS));
    let bus_read_state = state.eq(c.uint(S_BUS_RD, STATE_BITS));

    let row_sel = domain.reg_init("rowSel", c.uint(0, ADDR_WIDTH));
    let col_sel = domain.reg_init("colSel", c.uint(0, ADDR_WIDTH));
    let ba_sel = domain.reg_init("baSel", c.uint(0, BA_WIDTH));

    let bus_wdata = domain.reg_init("busWdata", zero_wide(c, BUS_DATA_WIDTH));
    let bus_wstrb = domain.reg_init("busWstrb", c.uint(0, BUS_DATA_WIDTH / 8));
    let bus_wen = domain.reg_init("busWen", c.uint(0, 1));
    let bus_user = domain.reg_init("busUser", c.uint(0, BUS_USER_WIDTH));
    let bus_id = domain.reg_init("busId", c.uint(0, BUS_ID_WIDTH));

    let command_n = domain.reg_init("commandN", c.uint(7, 3));
    let command_addr = domain.reg_init("commandAddr", c.uint(0, ADDR_WIDTH));
    let command_bank = domain.reg_init("commandBank", c.uint(0, BA_WIDTH));
    command_n.connect(c.uint(7, 3));
    let wr_cmd = command_n.eq(c.uint(4, 3));

    let control = Control {
        c,
        state,
        timer,
        command_n,
        command_addr,
        command_bank,
        row_sel,
        col_sel,
        ba_sel,
    };

    addr.connect(pair_node(c, command_addr, ADDR_WIDTH));
    ba.connect(pair_node(c, command_bank, BA_WIDTH));
    ras_n.connect(c.uint(1, 1).cat(command_n.bit(2)));
    cas_n.connect(c.uint(1, 1).cat(command_n.bit(1)));
    we_n.connect(c.uint(1, 1).cat(command_n.bit(0)));

    let dm_out_reg = domain.reg_init("dmOutReg", c.uint(0, DM_WORD_WIDTH));
    dm.connect(dm_out_reg);
    let odt_value = state.eq(c.uint(S_WR, STATE_BITS))
        | state.eq(c.uint(S_WR_TAIL, STATE_BITS))
        | state.eq(c.uint(S_BUS_WR, STATE_BITS))
        | state.eq(c.uint(S_BUS_WR_TAIL, STATE_BITS));
    odt.connect(odt_value);

    let cke_reg = domain.reg_init("ckeReg", c.uint(0, 1));
    let ddr_reset_n_reg = domain.reg_init("ddrResetNReg", c.uint(0, 1));
    cke.connect(cke_reg);
    device_reset_n.connect(ddr_reset_n_reg);

    let dq_out_reg = domain.reg_init("dqOutReg", c.uint(0, DQ_WORD_WIDTH));
    let dqs_out_reg = domain.reg_init("dqsOutReg", c.uint(dqs_idle, DQS_WORD_WIDTH));
    dq_out.connect(dq_out_reg);
    dq_oe.connect(!(read_state | bus_read_state));
    dqs_out.connect(dqs_out_reg);
    dqs_oe.connect(!(read_state | bus_read_state));

    c.when(
        last_cycle(c, domain, state, timer, S_RESET, RESET_CYCLES),
        || {
            control.enter(S_CKE_WAIT);
            ddr_reset_n_reg.connect(c.uint(1, 1));
        },
    );

    c.when(
        last_cycle(c, domain, state, timer, S_CKE_WAIT, CKE_CYCLES),
        || control.enter(S_CKE),
    );

    c.when(state.eq(c.uint(S_CKE, STATE_BITS)), || {
        cke_reg.connect(c.uint(1, 1));
        control.enter(S_TXP);
    });

    c.when(
        last_cycle(c, domain, state, timer, S_TXP, TXPR_CYCLES),
        || control.enter(S_MRS2),
    );
    c.when(
        last_cycle(c, domain, state, timer, S_MRS2, MRD_CYCLES),
        || control.enter(S_MRS3),
    );
    c.when(
        last_cycle(c, domain, state, timer, S_MRS3, MRD_CYCLES),
        || control.enter(S_MRS1),
    );
    c.when(
        last_cycle(c, domain, state, timer, S_MRS1, MRD_CYCLES),
        || control.enter(S_MRS0),
    );
    c.when(
        last_cycle(c, domain, state, timer, S_MRS0, DLLK_CYCLES),
        || control.enter(S_DLL),
    );
    c.when(state.eq(c.uint(S_DLL, STATE_BITS)), || control.enter(S_ZQ));
    c.when(state.eq(c.uint(S_ZQ, STATE_BITS)), || {
        control.enter(S_ZQ_WAIT);
    });

    let init_done = domain.reg_init("initDone", c.uint(0, 1));
    c.when(
        last_cycle(c, domain, state, timer, S_ZQ_WAIT, ZQINIT_CYCLES),
        || {
            control.enter(S_PRE_LEAD);
            init_done.connect(c.uint(1, 1));
        },
    );

    let round_in = domain.reg_init("roundIn", c.uint(0, 7));
    let round_done = round_in.eq(c.uint(95, 7));
    let round_in_next = round_done.mux(c.uint(0, 7), add_wrap(round_in, c.uint(1, 7), 7));
    let recent = domain.reg_init("recent", zero_wide(c, 96));
    let refresh = domain.reg_init("refresh", c.uint(0, 6));

    let tap = round_in.bits(4, 0);
    let calib_plane = round_in.bits(6, 5);
    let high_tap = mux_case(
        tap,
        &[
            (calib_plane.eq(c.uint(1, 2)), stepped(c, tap, 8)),
            (calib_plane.eq(c.uint(2, 2)), stepped(c, tap, -8)),
        ],
    );
    let high_tap_on = calib_plane.eq(c.uint(1, 2));
    let high_tap_back = calib_plane.eq(c.uint(2, 2));

    let aligned_at = domain.reg_init("alignedAt", c.uint(63, 6));
    let half_at = domain.reg_init("halfAt", c.uint(63, 6));
    let pass_reg = domain.reg_init("passReg", c.uint(0, 1));
    let aligned_reg = domain.reg_init("alignedReg", c.uint(63, 6));
    let align_locked = domain.reg_init("alignLocked", c.uint(0, 6));
    let align_got = domain.reg_init("alignGot", c.uint(0, 1));

    let fail_taps = domain.reg_init("failTaps", zero_wide(c, FAIL_TAPS_WIDTH));

    let calibrating = domain.reg_init("calibrating", c.uint(1, 1));
    let calibrated = domain.reg_init("calibrated", c.uint(0, 1));
    calibrated_port.connect(calibrated);
    let turn_pass = domain.reg_init("turnPass", c.uint(0, 1));
    let final_round = domain.reg_init("finalRound", c.uint(0, 1));
    let final_pass = domain.reg_init("finalPass", c.uint(0, 1));
    let own_pattern = calibrating | final_round;
    let miss_width = TAP_WIDTH + 1;

    let plane_miss_early = domain.reg_init("planeMissEarly", c.uint(0, miss_width));
    let plane_miss_on = domain.reg_init("planeMissOn", c.uint(0, miss_width));
    let plane_miss_back = domain.reg_init("planeMissBack", c.uint(0, miss_width));

    let plane_got_early = domain.reg_init("planeGotEarly", c.uint(0, 1));
    let plane_first_early = domain.reg_init("planeFirstEarly", c.uint(0, TAP_WIDTH));
    let plane_last_early = domain.reg_init("planeLastEarly", c.uint(0, TAP_WIDTH));
    let plane_got_on = domain.reg_init("planeGotOn", c.uint(0, 1));
    let plane_first_on = domain.reg_init("planeFirstOn", c.uint(0, TAP_WIDTH));
    let plane_last_on = domain.reg_init("planeLastOn", c.uint(0, TAP_WIDTH));
    let plane_got_back = domain.reg_init("planeGotBack", c.uint(0, 1));
    let plane_first_back = domain.reg_init("planeFirstBack", c.uint(0, TAP_WIDTH));
    let plane_last_back = domain.reg_init("planeLastBack", c.uint(0, TAP_WIDTH));

    let on_wins = domain.reg_init("onWins", c.uint(0, 1));
    let back_vs_early = domain.reg_init("backVsEarly", c.uint(0, 1));
    let back_vs_on = domain.reg_init("backVsOn", c.uint(0, 1));
    c.when(calibrating, || {
        on_wins.connect(plane_miss_on.lt(plane_miss_early));
        back_vs_early.connect(plane_miss_back.lt(plane_miss_early));
        back_vs_on.connect(plane_miss_back.lt(plane_miss_on));
    });

    let locked_plane = (back_vs_early & back_vs_on).mux(
        c.uint(2, 2),
        (on_wins & !back_vs_on).mux(c.uint(1, 2), c.uint(0, 2)),
    );

    let locked_first = domain.reg_init("lockedFirst", c.uint(0, TAP_WIDTH));
    let locked_last = domain.reg_init("lockedLast", c.uint(0, TAP_WIDTH));
    let locked_tap = domain.reg_init("lockedTap", c.uint(0, TAP_WIDTH));
    c.when(calibrating, || {
        locked_first.connect(mux_case(
            plane_first_early,
            &[
                (locked_plane.eq(c.uint(1, 2)), plane_first_on),
                (locked_plane.eq(c.uint(2, 2)), plane_first_back),
            ],
        ));
        locked_last.connect(mux_case(
            plane_last_early,
            &[
                (locked_plane.eq(c.uint(1, 2)), plane_last_on),
                (locked_plane.eq(c.uint(2, 2)), plane_last_back),
            ],
        ));
        let first = c.uint(0, 1).cat(locked_first);
        let last = c.uint(0, 1).cat(locked_last);
        locked_tap.connect((first + last).bits(TAP_WIDTH, 1));
    });

    let locked_high = mux_case(
        locked_tap,
        &[
            (locked_plane.eq(c.uint(1, 2)), stepped(c, locked_tap, 8)),
            (locked_plane.eq(c.uint(2, 2)), stepped(c, locked_tap, -8)),
        ],
    );
    delay_tap.connect(calibrating.mux(high_tap.cat(tap), locked_high.cat(locked_tap)));

    let write_shift = domain.reg_init("writeShift", c.uint(0, 2));

    let beat_words: Vec<Value> = (0..8u32)
        .map(|k| {
            let cal = c.uint(CAL_BEATS[k as usize], 16);
            let bus = bus_wdata.bits(16 * k + 15, 16 * k);
            own_pattern.mux(cal, bus)
        })
        .collect();

    c.when(state.eq(c.uint(S_ACT1, STATE_BITS)), || {
        control.enter(S_ACT1_WAIT);
    });
    c.when(
        last_cycle(c, domain, state, timer, S_ACT1_WAIT, TRCD_CYCLES),
        || control.enter(S_WR),
    );

    let write_frame_0 = reg_next_false(c, domain, "writeFrame0", wr_cmd);
    let write_frame_1 = reg_next_false(c, domain, "writeFrame1", write_frame_0);
    let write_frame_2 = reg_next_false(c, domain, "writeFrame2", write_frame_1);
    let write_frame_3 = reg_next_false(c, domain, "writeFrame3", write_frame_2);
    let write_frame = [write_frame_0, write_frame_1, write_frame_2, write_frame_3];
    c.when(write_frame[0], || {
        dq_out_reg.connect(word_node(c, &beat_words, [-1, -1, 0, 1]));
        dm_out_reg.connect(dm_word(c, own_pattern, bus_wstrb, [-1, -1, 0, 1]));
        dqs_out_reg.connect(staged_dqs_word(c, write_shift, 0));
    });
    c.when(write_frame[1], || {
        dq_out_reg.connect(word_node(c, &beat_words, [2, 3, 4, 5]));
        dm_out_reg.connect(dm_word(c, own_pattern, bus_wstrb, [2, 3, 4, 5]));
        dqs_out_reg.connect(staged_dqs_word(c, write_shift, 1));
    });
    c.when(write_frame[2], || {
        dq_out_reg.connect(word_node(c, &beat_words, [6, 7, -1, -1]));
        dm_out_reg.connect(dm_word(c, own_pattern, bus_wstrb, [6, 7, -1, -1]));
        dqs_out_reg.connect(staged_dqs_word(c, write_shift, 2));
    });
    c.when(write_frame[3], || {
        dq_out_reg.connect(c.uint(0, DQ_WORD_WIDTH));
        dm_out_reg.connect(c.uint(0, DM_WORD_WIDTH));
        dqs_out_reg.connect(staged_dqs_word(c, write_shift, 3));
    });
    c.when(
        last_cycle(c, domain, state, timer, S_WR, WRITE_CYCLES),
        || control.enter(S_WR_TAIL),
    );
    c.when(
        last_cycle(c, domain, state, timer, S_WR_TAIL, WR_TAIL_CYCLES),
        || {
            dqs_out_reg.connect(c.uint(dqs_idle, DQS_WORD_WIDTH));
            control.enter(S_PRE);
        },
    );
    c.when(state.eq(c.uint(S_PRE, STATE_BITS)), || {
        control.enter(S_PRE_WAIT);
    });
    c.when(
        last_cycle(c, domain, state, timer, S_PRE_WAIT, TRP_CYCLES),
        || control.enter(S_ACT2),
    );
    c.when(state.eq(c.uint(S_ACT2, STATE_BITS)), || {
        control.enter(S_ACT2_WAIT);
    });
    c.when(
        last_cycle(c, domain, state, timer, S_ACT2_WAIT, TRCD_CYCLES),
        || control.enter(S_RD),
    );

    let capture_samples = (CAPTURE_LAST - CAPTURE_FIRST + 1) * BEATS;
    let capture_bits = capture_samples * DQ_WIDTH;
    let check_offsets = capture_samples - 8 + 1;
    let captured = domain.reg_init("captured", zero_wide(c, capture_bits));

    let read_cycles = CAPTURE_LAST + 3;
    let read_width = ceil_log2(read_cycles + 1);
    let read_phase = domain.reg_init("readPhase", c.uint(0, read_width));
    let active_read = read_state | bus_read_state;
    read_phase.connect(active_read.mux(
        add_wrap(read_phase, c.uint(1, read_width), read_width),
        c.uint(0, read_width),
    ));
    let capture_open = domain.reg_init("captureOpen", c.uint(0, 1));
    capture_open.connect(
        read_phase.geq(c.uint(u64::from(CAPTURE_FIRST - 1), read_width))
            & read_phase.leq(c.uint(u64::from(CAPTURE_LAST - 1), read_width)),
    );

    let sample_word_node = sample_word(dq_in);
    let candidates: Vec<Value> = (0..BEATS)
        .map(|k| captured.bits(16 * k + 127, 16 * k))
        .collect();
    let cal_expected_value = cal_expected_word();
    let cal_expected = const_wide(c, cal_expected_value, 128);
    let cal_half = const_wide(c, cal_expected_value & u128::from(u64::MAX), 64);

    let matched: Vec<Value> = (0..check_offsets)
        .map(|k| domain.reg(&format!("matched{k:02}"), UInt(1)))
        .collect();
    let half_matched: Vec<Value> = (0..check_offsets)
        .map(|k| domain.reg(&format!("halfMatched{k:02}"), UInt(1)))
        .collect();

    let captured_word = reg_next_false(c, domain, "capturedWord", capture_open);
    let beats = BEATS as usize;
    c.when(captured_word, || {
        for k in 0..check_offsets as usize {
            if k < beats {
                matched[k].connect(candidates[k].eq(cal_expected));
                half_matched[k].connect(candidates[k].bits(63, 0).eq(cal_half));
            } else {
                matched[k].connect(matched[k - beats]);
                half_matched[k].connect(half_matched[k - beats]);
            }
        }
    });
    c.when(capture_open, || {
        let shifted = captured.bits(capture_bits - DQ_WORD_WIDTH - 1, 0);
        captured.connect(shifted.cat(sample_word_node));
    });

    c.when(
        last_cycle(c, domain, state, timer, S_RD, read_cycles),
        || {
            let aligned = encode_matches(c, &matched, 63, 6);
            let pass = aligned.neq(c.uint(63, 6));
            let half = encode_matches(c, &half_matched, 63, 6);
            half_at.connect(half);
            pass_reg.connect(pass);
            aligned_reg.connect(aligned);
        },
    );
    c.when(
        last_cycle(c, domain, state, timer, S_RD, read_cycles + 1),
        || {
            aligned_at.connect(aligned_reg);
            c.when(calibrating, || {
                recent.connect(recent.bits(94, 0).cat(pass_reg));
                c.when(pass_reg, || {
                    turn_pass.connect(c.uint(1, 1));
                    c.when(!align_got, || {
                        align_locked.connect(aligned_reg);
                        align_got.connect(c.uint(1, 1));
                    });
                    c.when(calib_plane.eq(c.uint(0, 2)), || {
                        c.when(!plane_got_early, || {
                            plane_first_early.connect(tap);
                            plane_got_early.connect(c.uint(1, 1));
                        });
                        plane_last_early.connect(tap);
                    });
                    c.when(high_tap_on, || {
                        c.when(!plane_got_on, || {
                            plane_first_on.connect(tap);
                            plane_got_on.connect(c.uint(1, 1));
                        });
                        plane_last_on.connect(tap);
                    });
                    c.when(high_tap_back, || {
                        c.when(!plane_got_back, || {
                            plane_first_back.connect(tap);
                            plane_got_back.connect(c.uint(1, 1));
                        });
                        plane_last_back.connect(tap);
                    });
                })
                .otherwise(|| {
                    let one_96 = const_wide(c, 1, FAIL_TAPS_WIDTH);
                    let shifted = (one_96 << round_in).bits(FAIL_TAPS_WIDTH - 1, 0);
                    fail_taps.connect(fail_taps | shifted);
                    c.when(calib_plane.eq(c.uint(0, 2)), || {
                        plane_miss_early.connect(add_wrap(
                            plane_miss_early,
                            c.uint(1, miss_width),
                            miss_width,
                        ));
                    });
                    c.when(calib_plane.eq(c.uint(1, 2)), || {
                        plane_miss_on.connect(add_wrap(
                            plane_miss_on,
                            c.uint(1, miss_width),
                            miss_width,
                        ));
                    });
                    c.when(calib_plane.eq(c.uint(2, 2)), || {
                        plane_miss_back.connect(add_wrap(
                            plane_miss_back,
                            c.uint(1, miss_width),
                            miss_width,
                        ));
                    });
                });
            });
            c.when(final_round, || {
                align_locked.connect(aligned_reg);
                final_pass.connect(pass_reg);
            });
            control.enter(S_ROUND);
        },
    );

    c.when(state.eq(c.uint(S_ROUND, STATE_BITS)), || {
        c.when(calibrating & round_done, || {
            c.when(!turn_pass & write_shift.neq(c.uint(2, 2)), || {
                write_shift.connect(add_wrap(write_shift, c.uint(1, 2), 2));
                turn_pass.connect(c.uint(0, 1));
                plane_miss_early.connect(c.uint(0, miss_width));
                plane_miss_on.connect(c.uint(0, miss_width));
                plane_miss_back.connect(c.uint(0, miss_width));
                plane_got_early.connect(c.uint(0, 1));
                plane_got_on.connect(c.uint(0, 1));
                plane_got_back.connect(c.uint(0, 1));
                plane_first_early.connect(c.uint(0, TAP_WIDTH));
                plane_first_on.connect(c.uint(0, TAP_WIDTH));
                plane_first_back.connect(c.uint(0, TAP_WIDTH));
                plane_last_early.connect(c.uint(0, TAP_WIDTH));
                plane_last_on.connect(c.uint(0, TAP_WIDTH));
                plane_last_back.connect(c.uint(0, TAP_WIDTH));
                align_got.connect(c.uint(0, 1));
                recent.connect(zero_wide(c, 96));
                fail_taps.connect(zero_wide(c, FAIL_TAPS_WIDTH));
            })
            .otherwise(|| {
                calibrating.connect(c.uint(0, 1));
                final_round.connect(c.uint(1, 1));
            });
            control.enter(S_PRE_LEAD);
        })
        .otherwise(|| {
            c.when(final_round, || {
                final_round.connect(c.uint(0, 1));
                calibrated.connect(final_pass);
                control.enter(S_BUS_IDLE);
            })
            .otherwise(|| {
                control.enter(S_PRE_LEAD);
            });
        });
        round_in.connect(round_in_next);
        refresh.connect(add_wrap(refresh, c.uint(1, 6), 6));
    });

    c.when(state.eq(c.uint(S_REFRESH, STATE_BITS)), || {
        control.enter(S_REFRESH_WAIT);
    });
    c.when(
        last_cycle(c, domain, state, timer, S_REFRESH_WAIT, TRFC_CYCLES),
        || control.enter(S_ACT1),
    );
    c.when(state.eq(c.uint(S_PRE_LEAD, STATE_BITS)), || {
        control.enter(S_PRE_LEAD_WAIT);
    });
    c.when(
        last_cycle(c, domain, state, timer, S_PRE_LEAD_WAIT, TRP_CYCLES),
        || {
            c.when(refresh.eq(c.uint(23, 6)), || {
                refresh.connect(c.uint(0, 6));
                control.enter(S_REFRESH);
            })
            .otherwise(|| {
                control.enter(S_ACT1);
            });
        },
    );

    let resp_valid = domain.reg_init("respValid", c.uint(0, 1));
    let resp_data = domain.reg_init("respData", zero_wide(c, BUS_DATA_WIDTH));
    let resp_user = domain.reg_init("respUser", c.uint(0, BUS_USER_WIDTH));
    let resp_id = domain.reg_init("respId", c.uint(0, BUS_ID_WIDTH));

    let ref_width = ceil_log2(REFRESH_INTERVAL_CYCLES + 1);
    let ref_timer = domain.reg_init("refTimer", c.uint(0, ref_width));
    let refresh_due = domain.reg_init("refreshDue", c.uint(0, 1));
    c.when(calibrated & !refresh_due, || {
        ref_timer.connect(add_wrap(ref_timer, c.uint(1, ref_width), ref_width));
        refresh_due
            .connect(ref_timer.eq(c.uint(u64::from(REFRESH_INTERVAL_CYCLES - 1), ref_width)));
    });

    let slot_bits = ceil_log2(BEATS);
    let words_back = align_locked.bits(5, slot_bits);
    let slot = align_locked.bits(slot_bits - 1, 0);
    let at_burst = bus_read_state
        & add_wrap(read_phase, words_back, read_width)
            .eq(c.uint(u64::from(CAPTURE_LAST), read_width));
    let take_burst = reg_next_false(c, domain, "takeBurst", at_burst);
    let align_slice = domain.reg("alignSlice", UInt(BUS_DATA_WIDTH));
    c.when(take_burst, || {
        align_slice.connect(mux_tree(slot, &candidates));
    });
    let rdata = read_data(align_slice);

    let idle = state.eq(c.uint(S_BUS_IDLE, STATE_BITS));
    let req_ready = idle & calibrated & !refresh_due & !resp_valid;
    req.ready.connect(req_ready);
    let bus_accepted = req.valid & req_ready;
    c.when(bus_accepted, || {
        bus_wdata.connect(req.bits.field("wdata"));
        bus_wstrb.connect(req.bits.field("wstrb"));
        bus_wen.connect(req.bits.field("wen"));
        bus_user.connect(req.bits.field("user"));
        bus_id.connect(req.bits.field("id"));
        let request_addr = req.bits.field("addr");
        row_sel.connect(request_addr.bits(28, 14));
        ba_sel.connect(request_addr.bits(13, 11));
        col_sel.connect(request_addr.bits(10, 4).cat(c.uint(0, 3)).pad(ADDR_WIDTH));
    });

    let bus_taken = reg_next_false(c, domain, "busTaken", bus_accepted);
    let start_access = idle & bus_taken;
    c.when(start_access, || control.enter(S_BUS_PRE));
    c.when(idle & !bus_taken & refresh_due, || {
        ref_timer.connect(c.uint(0, ref_width));
        refresh_due.connect(c.uint(0, 1));
        control.enter(S_BUS_REF_PRE);
    });

    c.when(state.eq(c.uint(S_BUS_PRE, STATE_BITS)), || {
        control.enter(S_BUS_PRE_WAIT);
    });
    c.when(
        last_cycle(c, domain, state, timer, S_BUS_PRE_WAIT, TRP_CYCLES),
        || control.enter(S_BUS_ACT),
    );
    c.when(state.eq(c.uint(S_BUS_ACT, STATE_BITS)), || {
        control.enter(S_BUS_ACT_WAIT);
    });
    c.when(
        last_cycle(c, domain, state, timer, S_BUS_ACT_WAIT, TRCD_CYCLES),
        || {
            c.when(bus_wen, || control.enter(S_BUS_WR))
                .otherwise(|| control.enter(S_BUS_RD));
        },
    );
    c.when(
        last_cycle(c, domain, state, timer, S_BUS_WR, WRITE_CYCLES),
        || control.enter(S_BUS_WR_TAIL),
    );
    c.when(
        last_cycle(c, domain, state, timer, S_BUS_WR_TAIL, WR_TAIL_CYCLES),
        || {
            dqs_out_reg.connect(c.uint(dqs_idle, DQS_WORD_WIDTH));
            resp_valid.connect(c.uint(1, 1));
            resp_data.connect(zero_wide(c, BUS_DATA_WIDTH));
            resp_user.connect(bus_user);
            resp_id.connect(bus_id);
            control.enter(S_BUS_IDLE);
        },
    );
    c.when(
        last_cycle(c, domain, state, timer, S_BUS_RD, read_cycles),
        || {
            resp_valid.connect(c.uint(1, 1));
            resp_data.connect(rdata);
            resp_user.connect(bus_user);
            resp_id.connect(bus_id);
            control.enter(S_BUS_IDLE);
        },
    );
    c.when(resp_valid & resp.ready, || {
        resp_valid.connect(c.uint(0, 1));
    });
    resp.valid.connect(resp_valid);
    resp.bits.field("data").connect(resp_data);
    resp.bits.field("user").connect(resp_user);
    resp.bits.field("id").connect(resp_id);

    c.when(state.eq(c.uint(S_BUS_REF_PRE, STATE_BITS)), || {
        control.enter(S_BUS_REF_PRE_WAIT);
    });
    c.when(
        last_cycle(c, domain, state, timer, S_BUS_REF_PRE_WAIT, TRP_CYCLES),
        || control.enter(S_BUS_REF),
    );
    c.when(state.eq(c.uint(S_BUS_REF, STATE_BITS)), || {
        control.enter(S_BUS_REF_WAIT);
    });
    c.when(
        last_cycle(c, domain, state, timer, S_BUS_REF_WAIT, TRFC_CYCLES),
        || control.enter(S_BUS_IDLE),
    );

    let accesses = domain.reg_init("accesses", c.uint(0, 32));
    c.when(start_access, || {
        accesses.connect(add_wrap(accesses, c.uint(1, 32), 32));
    });

    ila::mark("state", state);
    ila::mark("initDone", init_done);
    ila::mark("alignedAt", aligned_at);
    ila::mark("halfAt", half_at);
    ila::mark("tap", tap);
    ila::mark("calibPlane", calib_plane);
    ila::mark("calibrating", calibrating);
    ila::mark("calibrated", calibrated);
    ila::mark("finalRound", final_round);
    ila::mark("finalPass", final_pass);
    ila::mark("alignGot", align_got);
    ila::mark("alignLocked", align_locked);
    ila::mark("lockedPlane", locked_plane);
    ila::mark("lockedTap", locked_tap);
    ila::mark("writeShift", write_shift);
    ila::mark("recent", recent);
    for k in 0..(capture_samples / 4) {
        ila::mark(
            &format!("captured{k:02}"),
            captured.bits(64 * k + 63, 64 * k),
        );
    }
    ila::mark("failTaps", fail_taps);
    ila::mark("roundIn", round_in);
    ila::mark("accesses", accesses);
    ila::mark("respValid", resp_valid);
    ila::mark("respData", resp_data);
    ila::mark("dmOut", dm_out_reg);
    ila::mark("timer", timer);
    ila::mark("dqIn", dq_in);
}
