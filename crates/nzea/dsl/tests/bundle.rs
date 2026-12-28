use nzea::{
    Circuit, Decoupled, Field,
    Type::{self, Bool, Clock, UInt, UInt as Word},
    Valid, Value, bundle, decoupled, interface, valid,
};

mod address {
    use nzea::{Type::UInt, bundle};

    bundle! {
        pub(super) struct Address(w: u32) {
            base as "baseAddr": UInt(w),
            offset: UInt(4),
        }
    }
}

bundle! {
    struct Request(w: u32) {
        addr: address::Address(w),
        data: Valid(UInt(w)),
    }
}

interface! {
    struct RequestIo(w: u32) {
        clock: Input(Clock),
        req: Input(Decoupled(Request(w))),
        saved: Output(Request(w)),
    }
}

#[test]
fn nested_payload_can_be_registered_muxed_and_rebound_as_a_whole() {
    let ports = RequestIo::ports(16);
    assert!(matches!(&ports[1], nzea::Port::Input("req", ty) if *ty == decoupled(Request::ty(16))));
    let c = Circuit::with_ports("Saved", &ports);
    let io = RequestIo::bind(&c);
    assert_eq!(io.req.bits.addr.base.width(), 16);
    assert_eq!(io.req.bits.data.bits.width(), 16);
    assert_eq!(io.req.bits.data.valid.width(), 1);
    assert_eq!(io.req.value().ty(), c.signal("req").ty());
    let reg = c.reg("last", Request::ty(16), io.clock);
    io.req.ready.connect(c.uint(1, 1));
    let next = io.req.fire().mux(io.req.bits.value(), reg);
    reg.connect(next);
    io.saved.connect(Request::view(reg));
    let raw: Decoupled<'_> = io.req.untyped();
    assert_eq!(raw.bits.ty(), reg.ty());
    assert_eq!(Valid::bind(io.req.bits.data.value()).bits.width(), 16);
    nzea_test::lower(&c, "Saved");
}

bundle! {
    struct Bus(w: u32) {
        req: Decoupled(Request(w)),
        resp: Flipped(Decoupled(Valid(address::Address(w)))),
    }
}

interface! {
    struct BusIo(w: u32) {
        r#in: Input(Bus(w)),
        accepted as "didFire": Output(Bool),
    }
}

#[test]
fn nested_instance_preserves_flipped_ready_and_response_flow() {
    let ports = BusIo::ports(8);
    let c = Circuit::with_ports("Bridge", &ports);
    let child = c.define("Responder", &ports, |m| {
        let io = BusIo::bind(m);
        let req = io.r#in.req;
        let resp = io.r#in.resp;
        req.ready.connect(resp.ready);
        resp.valid.connect(req.valid);
        resp.bits.valid.connect(req.bits.data.valid);
        resp.bits.bits.connect(req.bits.addr);
        io.accepted.connect(req.fire());
    });
    let io = BusIo::bind(&c);
    let responder = BusIo::instance(&c.instance("child", &child));
    responder.r#in.connect(io.r#in);
    io.accepted.connect(responder.accepted);
    assert_eq!(responder.r#in.resp.bits.bits.base.width(), 8);
    nzea_test::simulate(
        &c,
        "Bridge",
        r#"
module tb;
  reg in_req_valid, in_req_bits_data_valid, in_resp_ready;
  reg [7:0] in_req_bits_addr_baseAddr, in_req_bits_data_bits;
  reg [3:0] in_req_bits_addr_offset;
  wire in_req_ready, in_resp_valid, in_resp_bits_valid, didFire;
  wire [7:0] in_resp_bits_bits_baseAddr;
  wire [3:0] in_resp_bits_bits_offset;
  Bridge dut(.*);
  initial begin
    in_req_bits_addr_baseAddr = 8'ha5;
    in_req_bits_addr_offset = 4'h7;
    in_req_bits_data_bits = 8'h12;
    for (integer i = 0; i < 8; i++) begin
      {in_req_valid, in_req_bits_data_valid, in_resp_ready} = i;
      #1;
      if (in_req_ready !== in_resp_ready || in_resp_valid !== in_req_valid ||
          didFire !== (in_req_valid && in_resp_ready)) $fatal(1, "handshake");
      if (in_resp_bits_valid !== in_req_bits_data_valid ||
          in_resp_bits_bits_baseAddr !== 8'ha5 ||
          in_resp_bits_bits_offset !== 4'h7) $fatal(1, "payload");
    end
    $display("BEHAVIOR_PASS nested");
    $finish;
  end
endmodule
"#,
    );
}

fn dynamic(w: u32) -> Type {
    Type::Bundle(vec![Field::aligned("x", UInt(w))])
}

bundle! {
    struct Mixed(w: u32) {
        dynamic: dynamic(w),
        word: Raw(Word(w)),
        raw: Request::ty(w),
        old_valid: valid(UInt(w)),
        old_stream: decoupled(UInt(w)),
        lanes: UInt(w).vector(2),
        typed: Valid(dynamic(w)),
    }
}

#[test]
fn raw_type_expressions_and_destructuring_remain_available() {
    let c = Circuit::with_ports("Legacy", &[nzea::Port::Input("bus", Mixed::ty(12))]);
    let Mixed {
        dynamic,
        word,
        raw,
        old_valid,
        old_stream,
        lanes,
        typed,
    } = Mixed::bind(c.signal("bus"));
    let _: [Value<'_>; 7] = [dynamic, word, raw, old_valid, old_stream, lanes, typed.bits];
    assert_eq!(word.width(), 12);
    assert_eq!(typed.bits.field("x").width(), 12);
    assert_eq!(lanes.index(1).width(), 12);
    assert_eq!(Request::bind(raw).addr.offset.width(), 4);
    old_stream.field("ready").connect(c.uint(1, 1));
    assert!(c.verify());
}
