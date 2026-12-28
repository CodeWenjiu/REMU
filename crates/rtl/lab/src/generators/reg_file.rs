use nzea::{
    Circuit, Generator, Port,
    Type::{Bool, Clock, UInt},
    interface, mux_tree,
};

interface! {
    pub(crate) struct RegFileIo(data_width: u32, addr_width: u32) {
        clk: Input(Clock),
        waddr: Input(UInt(addr_width)),
        raddr1: Input(UInt(addr_width)),
        raddr2: Input(UInt(addr_width)),
        wen: Input(Bool),
        wdata: Input(UInt(data_width)),
        rdata1: Output(UInt(data_width)),
        rdata2: Output(UInt(data_width)),
    }
}

pub(crate) struct RegFileGen {
    data_width: u32,
    addr_width: u32,
}

impl RegFileGen {
    pub(crate) fn new(data_width: i32, addr_width: i32) -> Result<Self, String> {
        if data_width < 1 {
            return Err(format!("dataWidth must be >= 1, got {data_width}"));
        }
        if !(1..=16).contains(&addr_width) {
            return Err(format!("addrWidth must be in 1..16, got {addr_width}"));
        }
        Ok(Self {
            data_width: data_width as u32,
            addr_width: addr_width as u32,
        })
    }
}

impl Generator for RegFileGen {
    const NAME: &'static str = "reg_file";

    fn ports(&self) -> Vec<Port<'static>> {
        RegFileIo::ports(self.data_width, self.addr_width)
    }

    fn architecture(&self, c: &Circuit) {
        let io = RegFileIo::bind(c);
        let width = self.data_width;
        let addr_width = self.addr_width;
        let depth = 1u32 << addr_width;
        let mut registers = Vec::with_capacity((depth - 1) as usize);
        for index in 1..depth {
            registers.push(c.reg(&format!("xregs{index}"), UInt(width), io.clk));
        }
        let mut read_values = Vec::with_capacity(depth as usize);
        read_values.push(c.uint(0, width));
        read_values.extend(registers.iter().copied());
        c.when(io.wen & io.waddr.neq(c.uint(0, addr_width)), || {
            for (index, register) in registers.iter().enumerate() {
                let target = c.uint(u64::from(index as u32 + 1), addr_width);
                c.when(io.waddr.eq(target), || (*register).connect(io.wdata));
            }
        });
        io.rdata1.connect(mux_tree(io.raddr1, &read_values));
        io.rdata2.connect(mux_tree(io.raddr2, &read_values));
    }
}
