use nzea::{Circuit, Generator, Port, Type::UInt, interface, mux_tree};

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
        if data_width < 2 || (data_width & (data_width - 1)) != 0 {
            return Err(format!(
                "dataWidth must be a power of two >= 2, got {data_width}"
            ));
        }
        Ok(Self {
            width: data_width as u32,
        })
    }
}

impl Generator for ShifterGen {
    const NAME: &'static str = "shifter";

    fn ports(&self) -> Vec<Port<'static>> {
        ShifterIo::ports(self.width)
    }

    fn architecture(&self, c: &Circuit) {
        let width = self.width;
        let io = ShifterIo::bind(c);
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
