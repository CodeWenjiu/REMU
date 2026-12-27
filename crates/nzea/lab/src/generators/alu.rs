use nzea::{
    Circuit, Generator, Port,
    Type::{Bool, UInt},
    interface, mux_tree, prefix_add, prefix_lt, prefix_sub,
};

interface! {
    pub(crate) struct AluIo(width: u32) {
        a as "A": Input(UInt(width)),
        b as "B": Input(UInt(width)),
        alu_op as "ALUop": Input(UInt(3)),
        overflow as "Overflow": Output(Bool),
        carry_out as "CarryOut": Output(Bool),
        zero as "Zero": Output(Bool),
        result as "Result": Output(UInt(width)),
    }
}

pub(crate) struct AluGen {
    width: u32,
}

impl AluGen {
    pub(crate) fn new(data_width: i32) -> Result<Self, String> {
        if data_width < 2 {
            return Err(format!("dataWidth must be >= 2, got {data_width}"));
        }
        Ok(Self {
            width: data_width as u32,
        })
    }
}

impl Generator for AluGen {
    const NAME: &'static str = "alu";

    fn ports(&self) -> Vec<Port<'static>> {
        AluIo::ports(self.width)
    }

    fn architecture(&self, c: &Circuit) {
        let width = self.width;
        let io = AluIo::bind(c);
        let (sum, carry) = prefix_add(c, "add", io.a, io.b, c.uint(0, 1));
        let (difference, borrow) = prefix_sub(c, "sub", io.a, io.b);
        let and_value = io.a & io.b;
        let or_value = io.a | io.b;
        let xor_value = io.a ^ io.b;
        let nor_value = !(io.a | io.b);
        let a_sign = io.a.bit(width - 1);
        let b_sign = io.b.bit(width - 1);
        let signs_differ = a_sign ^ b_sign;
        let unsigned_less = prefix_lt(c, "lt", io.a, io.b);
        let signed_less = signs_differ.mux(a_sign, unsigned_less);
        let signed_less_value = c.uint(0, width - 1).cat(signed_less);
        let unsigned_less_value = c.uint(0, width - 1).cat(unsigned_less);
        let values = [
            and_value,
            or_value,
            sum,
            unsigned_less_value,
            xor_value,
            nor_value,
            difference,
            signed_less_value,
        ];
        let result = mux_tree(io.alu_op, &values);
        let is_add = io.alu_op.eq(c.uint(2, 3));
        let is_sub = io.alu_op.eq(c.uint(6, 3));
        let result_sign = result.bit(width - 1);
        let add_overflow = !(a_sign ^ b_sign) & (result_sign ^ a_sign);
        let sub_overflow = (a_sign ^ b_sign) & (result_sign ^ a_sign);
        io.result.connect(result);
        io.zero.connect(result.eq(c.uint(0, width)));
        io.carry_out.connect((is_add & carry) | (is_sub & borrow));
        io.overflow
            .connect((is_add & add_overflow) | (is_sub & sub_overflow));
    }
}
