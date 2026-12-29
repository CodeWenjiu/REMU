use nzea::Value;
use rtl_common::arith::{add_wrap, prefix_increment};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PcStep {
    Native,
    Prefix,
}

pub(crate) fn stride<'a>(pc: Value<'a>, short: Option<Value<'a>>) -> Value<'a> {
    let word = pc.uint_like(4);
    short.map_or(word, |s| s.mux(pc.uint_like(2), word))
}

impl PcStep {
    pub(crate) fn advance<'a>(
        self,
        name: &str,
        pc: Value<'a>,
        short: Option<Value<'a>>,
    ) -> Value<'a> {
        if self == Self::Native {
            return add_wrap(pc, stride(pc, short), pc.width());
        }
        let word = pc.bits(pc.width() - 1, 2);
        let next = prefix_increment(name, word);
        if let Some(short) = short {
            (!short | pc.bit(1))
                .mux(next, word)
                .cat(pc.bit(1) ^ short)
                .cat(pc.bit(0))
        } else {
            next.cat(pc.bits(1, 0))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PcStep;
    use nzea::{
        Circuit, Generator,
        Type::{Bool, UInt},
        interface,
    };

    interface! {
        struct StepIo(width: u32) {
            pc: Input(UInt(width)),
            short: Input(Bool),
            equivalent: Output(Bool),
        }
    }

    struct StepCheck(u32);

    impl Generator for StepCheck {
        const NAME: &'static str = "StepCheck";
        type Io<'a> = StepIo<'a>;

        fn parameters(&self) -> u32 {
            self.0
        }

        fn architecture<'a>(&self, _: &'a Circuit, io: Self::Io<'a>) {
            let equal = |name, short| {
                let expected = PcStep::Native.advance(name, io.pc, short);
                PcStep::Prefix.advance(name, io.pc, short).eq(expected)
            };
            io.equivalent
                .connect(equal("word", None) & equal("mixed", Some(io.short)));
        }
    }

    #[test]
    fn prefix_and_native_steps_agree_for_every_pc_and_instruction_length() {
        for width in [32, 64] {
            let dir = nzea_test::lower(&StepCheck(width).elaborate(), StepCheck::NAME);
            let script = "read_verilog -sv design.sv; prep -top StepCheck;
                          sat -verify -prove equivalent 1 -show-inputs";
            nzea_test::run("yosys", &["-p", script], dir.path());
        }
    }
}
