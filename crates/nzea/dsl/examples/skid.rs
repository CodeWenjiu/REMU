use std::io::{self, Write};

use nzea::{
    Circuit, Decoupled,
    Type::{Bool, Clock, UInt},
    decoupled, interface, skid,
};

interface! {
    pub struct SkidIo(width: u32) {
        clk: Input(Clock),
        rst: Input(Bool),
        flush: Input(Bool),
        src: Input(decoupled(UInt(width))),
        dst: Output(decoupled(UInt(width))),
    }
}

fn main() -> io::Result<()> {
    let width: u32 = std::env::args()
        .nth(1)
        .expect("expected payload width")
        .parse()
        .expect("invalid width");
    let c = Circuit::with_ports("Skid", &SkidIo::ports(width));
    let io = SkidIo::bind(&c);
    skid(
        &c,
        "req",
        io.clk,
        io.rst,
        io.flush,
        Decoupled::bind(io.src),
        Decoupled::bind(io.dst),
    );
    assert!(c.verify());
    io::stdout().lock().write_all(&c.bytecode())
}
