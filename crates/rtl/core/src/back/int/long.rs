use super::{MulStyle, div::DivIo, mul::MulIo};
use nzea::{
    Domain,
    Type::{Bool, UInt},
    Value, bundle,
};
use rtl_common::stat::stats;

bundle! {
    pub struct LongResult(width: u32, depth: u32) {
        tag: UInt(depth.ilog2()),
        data: UInt(width),
    }
}

bundle! {
    pub struct LongPort(width: u32, depth: u32) {
        ready: Bool,
        tag: UInt(depth.ilog2()),
        kill: Bool,
        accepted: Flipped(Bool),
        result: Flipped(Valid(LongResult(width, depth))),
    }
}

#[nzea::named]
pub(super) fn schedule<'a>(
    domain: Domain<'a>,
    port: LongPort<'a>,
    style: MulStyle,
    mul: MulIo<'a>,
    div: DivIo<'a>,
    mul_sel: Value<'a>,
    div_sel: Value<'a>,
) {
    let c = domain.circuit();
    let zero = c.uint(0, 1);
    let kill = port.kill;
    let tag = port.tag;
    let launch = port.ready & !kill & mul.reset_n;
    let (start_mul, mul_tag) = if style.pipelined() {
        let delayed = (0..style.stages()).fold(tag, |prev, _| domain.reg_next(prev));
        (mul_sel & launch, delayed)
    } else {
        let busy = domain.reg_init(zero);
        let start = mul_sel & launch & !busy;
        busy.connect((busy | start) & !mul.done & !kill);
        (start, domain.reg_enable(tag, start))
    };
    let div_busy = domain.reg_init_named("divBusy", zero);
    let pending = domain.reg_init(zero);
    let start_div = div_sel & launch & !div_busy;
    let div_tag = domain.reg_enable(tag, start_div);
    mul.start.connect(start_mul);
    div.start.connect(start_div);
    mul.kill.connect(kill);
    div.kill.connect(kill);
    port.accepted.connect(start_mul | start_div);

    // The multiplier cannot stall; Div retains its result until the next start.
    let div_ready = div.done | pending;
    let conflict = div_ready & mul.done & !kill;
    pending.connect(conflict);
    div_busy.connect((div_busy | start_div) & !(div_ready & !mul.done) & !kill);
    let result = port.result;
    result.valid.connect((mul.done | div_ready) & !kill);
    let bits = result.bits;
    bits.tag.connect(mul.done.mux(mul_tag, div_tag));
    bits.data.connect(mul.done.mux(mul.data, div.data));
    stats! {
        core.back.int.throughput("Retire throughput") {
            result_conflict("cycles a multiply delays a divide result") => conflict,
        }
    }
}
