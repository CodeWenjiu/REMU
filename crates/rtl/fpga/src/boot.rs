use crate::ila;
use nzea::{
    Circuit, Decoupled, Domain, Generator, Port,
    Type::{Bool, Clock},
    Value, interface,
};
use rtl_common::arith::{add_wrap, sub_wrap};
use rtl_common::signals::dbus;
use rtl_device::{UartRx, UartRxIo};

const STATE_BITS: u32 = 3;
const S_IDLE: u64 = 0;
const S_ADDR: u64 = 1;
const S_SIZE: u64 = 2;
const S_DATA: u64 = 3;
const S_WR_REQ: u64 = 4;
const S_WR_RESP: u64 = 5;
const S_DONE: u64 = 6;
const MAGIC: u64 = 0xb007_b007;

const BUS_WIDTH: u32 = 32;
const BUS_USER_WIDTH: u32 = 6;
const BUS_ID_WIDTH: u32 = 1;

const BLINK_WIDTH: u32 = 26;
const PWM_BITS: u32 = 8;
const PWM_ON_CYCLES: u64 = 25;

interface! {
    pub struct BootDdrIo() {
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        rxd: Input(Bool),
        boot_hold_n as "bootHoldN": Output(Bool),
        load: Output(dbus(BUS_WIDTH)),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootDdr {
    pub clock_hz: u32,
    pub line_hz: u32,
}

impl BootDdr {
    pub fn new(clock_hz: u32, line_hz: u32) -> Self {
        let boot = Self { clock_hz, line_hz };
        boot.validate();
        boot
    }

    #[track_caller]
    pub fn validate(&self) {
        let _ = UartRx::new(self.clock_hz, self.line_hz);
    }
}

impl Generator for BootDdr {
    const NAME: &'static str = "BootDdr";

    fn ports(&self) -> Vec<Port<'static>> {
        self.validate();
        BootDdrIo::ports()
    }

    fn architecture(&self, c: &Circuit) {
        self.validate();
        let io = BootDdrIo::bind(c);
        let domain = c.domain(io.clock, (!io.reset_n).as_async_reset());

        let rx = UartRx::new(self.clock_hz, self.line_hz);
        let rx_def = rx.define(c);
        let rx_instance = c.instance("rx", &rx_def);
        let rx_io = UartRxIo::instance(&rx_instance);
        rx_io.clock.connect(io.clock);
        rx_io.reset_n.connect(io.reset_n);
        rx_io.rxd.connect(io.rxd);

        let state = domain.reg_init("state", c.uint(S_IDLE, STATE_BITS));
        let shift = domain.reg_init("shift", c.uint(0, 32));
        let byte = domain.reg_init("byte", c.uint(0, 3));
        let magic_low = domain.reg_init("magicLow", c.uint(0, 32));
        let addr = domain.reg_init("addr", c.uint(0, 32));
        let words = domain.reg_init("words", c.uint(0, 32));
        let words_left = domain.reg_init("wordsLeft", c.uint(0, 32));
        let written = domain.reg_init("written", c.uint(0, 32));
        let loaded = domain.reg_init("loaded", c.uint(0, 1));

        let rx_data = rx_io.data;
        let rx_valid = rx_io.valid;
        let word = rx_data.cat(shift.bits(31, 8));
        let magic_shift = rx_data.cat(magic_low.bits(31, 8));
        let at_word = byte.eq(c.uint(3, 3));

        c.when(rx_valid, || {
            shift.connect(word);
            byte.connect(add_wrap(byte, c.uint(1, 3), 3));
            magic_low.connect(magic_shift);
        });

        c.when(state.eq(c.uint(S_IDLE, STATE_BITS)), || {
            c.when(magic_low.eq(c.uint(MAGIC, 32)), || {
                state.connect(c.uint(S_ADDR, STATE_BITS));
                byte.connect(c.uint(0, 3));
            });
        });

        c.when(state.eq(c.uint(S_ADDR, STATE_BITS)), || {
            c.when(rx_valid & at_word, || {
                addr.connect(word);
                byte.connect(c.uint(0, 3));
                state.connect(c.uint(S_SIZE, STATE_BITS));
            });
        });

        c.when(state.eq(c.uint(S_SIZE, STATE_BITS)), || {
            c.when(rx_valid & at_word, || {
                words.connect(word);
                words_left.connect(word);
                byte.connect(c.uint(0, 3));
                let next = word
                    .eq(c.uint(0, 32))
                    .mux(c.uint(S_DONE, STATE_BITS), c.uint(S_DATA, STATE_BITS));
                state.connect(next);
            });
        });

        c.when(state.eq(c.uint(S_DATA, STATE_BITS)), || {
            c.when(rx_valid & at_word, || {
                byte.connect(c.uint(0, 3));
                state.connect(c.uint(S_WR_REQ, STATE_BITS));
            });
        });

        let load = io.load;
        let req = Decoupled::bind(load.field("req"));
        let resp = Decoupled::bind(load.field("resp"));
        let word_bytes = BUS_WIDTH / 8;
        req.valid.connect(state.eq(c.uint(S_WR_REQ, STATE_BITS)));
        req.bits.field("addr").connect(addr);
        req.bits.field("wdata").connect(shift);
        req.bits
            .field("wstrb")
            .connect(c.uint((1u64 << word_bytes) - 1, word_bytes));
        req.bits.field("wen").connect(c.uint(1, 1));
        req.bits.field("user").connect(c.uint(0, BUS_USER_WIDTH));
        req.bits.field("id").connect(c.uint(0, BUS_ID_WIDTH));
        resp.ready.connect(c.uint(1, 1));

        c.when(state.eq(c.uint(S_WR_REQ, STATE_BITS)), || {
            c.when(req.ready, || {
                state.connect(c.uint(S_WR_RESP, STATE_BITS));
            });
        });

        c.when(state.eq(c.uint(S_WR_RESP, STATE_BITS)), || {
            c.when(resp.valid, || {
                written.connect(add_wrap(written, c.uint(1, 32), 32));
                addr.connect(add_wrap(addr, c.uint(u64::from(word_bytes), 32), 32));
                words_left.connect(sub_wrap(words_left, c.uint(1, 32), 32));
                let next = words_left
                    .eq(c.uint(1, 32))
                    .mux(c.uint(S_DONE, STATE_BITS), c.uint(S_DATA, STATE_BITS));
                state.connect(next);
            });
        });

        c.when(state.eq(c.uint(S_DONE, STATE_BITS)), || {
            magic_low.connect(c.uint(0, 32));
            loaded.connect(loaded | words.neq(c.uint(0, 32)));
            state.connect(c.uint(S_IDLE, STATE_BITS));
        });

        let idle_or_done =
            state.eq(c.uint(S_IDLE, STATE_BITS)) | state.eq(c.uint(S_DONE, STATE_BITS));
        io.boot_hold_n.connect(loaded & idle_or_done);

        ila::mark("bootState", state);
        ila::mark("bootMagic", magic_low);
        ila::mark("bootAddr", addr);
        ila::mark("bootWords", words);
        ila::mark("bootWritten", written);
        ila::mark("rx_data", rx_data);
        ila::mark("rx_valid", rx_valid);
    }
}

interface! {
    pub struct BlinkersIo() {
        clock50: Input(Clock),
        reset_n50 as "resetN50": Input(Bool),
        clock100: Input(Clock),
        reset_n100 as "resetN100": Input(Bool),
        finished: Input(Bool),
        led1: Output(Bool),
        led2: Output(Bool),
    }
}

pub struct Blinkers;

fn blink<'a>(c: &'a Circuit, domain: Domain<'a>, name: &str, steady: Value<'a>) -> Value<'a> {
    let count = domain.reg_init(&format!("{name}Count"), c.uint(0, BLINK_WIDTH));
    count.connect(add_wrap(count, c.uint(1, BLINK_WIDTH), BLINK_WIDTH));
    let lit = count.bit(BLINK_WIDTH - 1) | steady;
    let window = domain.reg_init(&format!("{name}Window"), c.uint(0, PWM_BITS));
    window.connect(add_wrap(window, c.uint(1, PWM_BITS), PWM_BITS));
    let on = window.lt(c.uint(PWM_ON_CYCLES, PWM_BITS));
    !(lit & on)
}

impl Generator for Blinkers {
    const NAME: &'static str = "Blinkers";

    fn ports(&self) -> Vec<Port<'static>> {
        BlinkersIo::ports()
    }

    fn architecture(&self, c: &Circuit) {
        let io = BlinkersIo::bind(c);

        let domain50 = c.domain(io.clock50, (!io.reset_n50).as_async_reset());
        let led1 = blink(c, domain50, "led50", c.uint(0, 1));
        io.led1.connect(led1);

        let domain100 = c.domain(io.clock100, (!io.reset_n100).as_async_reset());
        let led2 = blink(c, domain100, "led100", io.finished);
        io.led2.connect(led2);
    }
}
