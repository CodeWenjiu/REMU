use super::{MulStyle, div::DivIo, mul::MulIo};
use nzea::{Domain, Field, Type, Value, valid};

pub(super) fn port(width: u32, depth: u32) -> Field {
    use Type::{Bool, Bundle, UInt};
    let tag = UInt(depth.ilog2());
    let result = valid(Bundle(vec![
        Field::aligned("tag", tag.clone()),
        Field::aligned("data", UInt(width)),
    ]));
    Field::aligned(
        "long",
        Bundle(vec![
            Field::aligned("ready", Bool),
            Field::aligned("tag", tag),
            Field::aligned("kill", Bool),
            Field::flipped("accepted", Bool),
            Field::flipped("result", result),
        ]),
    )
}

pub(super) fn schedule<'a>(
    domain: Domain<'a>,
    port: Value<'a>,
    style: MulStyle,
    mul: MulIo<'a>,
    div: DivIo<'a>,
    mul_sel: Value<'a>,
    div_sel: Value<'a>,
) {
    let c = domain.circuit();
    let zero = c.uint(0, 1);
    let kill = port.field("kill");
    let tag = port.field("tag");
    let launch = port.field("ready") & !kill & mul.reset_n;
    let (start_mul, mul_tag) = if style.pipelined() {
        let delayed = (0..style.stages()).fold(tag, |prev, stage| {
            let next = domain.reg(&format!("mulTag{stage}"), tag.ty());
            next.connect(prev);
            next
        });
        (mul_sel & launch, delayed)
    } else {
        let busy = domain.reg_init("mulBusy", zero);
        let start = mul_sel & launch & !busy;
        busy.connect((busy | start) & !mul.done & !kill);
        (start, domain.reg_enable("mulTag", tag, start))
    };
    let div_busy = domain.reg_init("divBusy", zero);
    let pending = domain.reg_init("divPending", zero);
    let start_div = div_sel & launch & !div_busy;
    let div_tag = domain.reg_enable("divTag", tag, start_div);
    mul.start.connect(start_mul);
    div.start.connect(start_div);
    mul.kill.connect(kill);
    div.kill.connect(kill);
    port.field("accepted").connect(start_mul | start_div);

    // The multiplier cannot stall; Div retains its result until the next start.
    let div_ready = div.done | pending;
    let conflict = div_ready & mul.done & !kill;
    pending.connect(conflict);
    div_busy.connect((div_busy | start_div) & !(div_ready & !mul.done) & !kill);
    let result = port.field("result");
    result
        .field("valid")
        .connect((mul.done | div_ready) & !kill);
    let bits = result.field("bits");
    bits.field("tag").connect(mul.done.mux(mul_tag, div_tag));
    bits.field("data").connect(mul.done.mux(mul.data, div.data));
    if rtl_common::stat::active() {
        let scope = rtl_common::stat::StatScope::root()
            .child("core")
            .child("back")
            .child("int");
        let region = rtl_common::stat::StatRegion::new("throughput", "Retire throughput");
        scope
            .stat(
                c,
                mul.clock,
                mul.reset_n,
                "result_conflict",
                &region,
                "cycles a multiply delays a divide result",
            )
            .inc(conflict);
    }
}
