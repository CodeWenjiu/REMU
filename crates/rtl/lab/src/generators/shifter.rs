use nzea::{Circuit, Generator, Type::UInt, interface, mux_tree};
use remu_macro::require_power_of_two;

interface! {
    pub(crate) struct ShifterIo(data_width: u32) {
        a as "A": Input(UInt(data_width)),
        b as "B": Input(UInt(data_width.ilog2())),
        shift_op as "Shiftop": Input(UInt(2)),
        result as "Result": Output(UInt(data_width)),
    }
}

pub(crate) struct ShifterGen {
    width: u32,
}

impl ShifterGen {
    pub(crate) fn new(data_width: i32) -> Result<Self, String> {
        require_power_of_two!("dataWidth", data_width, 2);
        Ok(Self {
            width: data_width as u32,
        })
    }
}

impl Generator for ShifterGen {
    const NAME: &'static str = "shifter";
    type Io<'a> = ShifterIo<'a>;

    fn parameters(&self) -> u32 {
        self.width
    }

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let width = self.width;
        let mut left_values = Vec::with_capacity(width as usize);
        let mut logical_values = Vec::with_capacity(width as usize);
        let mut arithmetic_values = Vec::with_capacity(width as usize);
        for shift in 0..width {
            left_values.push((io.a << shift).bits(width - 1, 0));
            logical_values.push((io.a >> shift).pad(width));
            arithmetic_values.push((io.a.as_sint() >> shift).pad(width).as_uint());
        }
        let left = mux_tree(io.b, &left_values);
        let logical_right = mux_tree(io.b, &logical_values);
        let arithmetic_right = mux_tree(io.b, &arithmetic_values);
        io.result.connect(mux_tree(
            io.shift_op,
            &[left, c.uint(0, width), logical_right, arithmetic_right],
        ));
    }
}
