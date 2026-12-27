use std::io::{self, Write};

use nzea::{
    Circuit, Decoupled,
    Type::{Bool, Clock, UInt},
    decoupled, fifo, interface,
};

interface! {
    pub struct FifoIo(width: u32) {
        clk: Input(Clock),
        rst: Input(Bool),
        flush: Input(Bool),
        src: Input(decoupled(UInt(width))),
        dst: Output(decoupled(UInt(width))),
    }
}

fn main() -> io::Result<()> {
    let mut args = std::env::args().skip(1);
    let width: u32 = args
        .next()
        .expect("expected payload width")
        .parse()
        .expect("invalid width");
    let depth: u32 = args
        .next()
        .expect("expected FIFO depth")
        .parse()
        .expect("invalid depth");
    let c = Circuit::with_ports("Fifo", &FifoIo::ports(width));
    let io = FifoIo::bind(&c);
    fifo(
        c.domain(io.clk, io.rst),
        "queue",
        depth,
        io.flush,
        Decoupled::bind(io.src),
        Decoupled::bind(io.dst),
    );
    assert!(c.verify());
    io::stdout().lock().write_all(&c.bytecode())
}
