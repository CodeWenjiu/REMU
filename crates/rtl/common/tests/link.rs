use nzea::{
    Circuit, Endpoint, Interface,
    Type::{Bool, Clock},
    bundle, interface, link,
};
use rtl_common::fabric::{
    AddrRange, AddressMap, Buffer, BufferPolicy::Slice, LiteBus, LiteBusCrossbar, LiteBusShape,
    MasterPort, RoToRw, SlaveKind, SlavePort, WidenUser,
};

interface! {
    struct BridgeIo() {
        #[clock]
        clock: Input(Clock),
        #[reset(active_low)]
        reset_n: Input(Bool),
        flush: Input(Bool),
        fetch: Input(LiteBus(LiteBusShape::ibus(32))),
        memory: Output(LiteBus(LiteBusShape::dbus(32))),
    }
}

#[test]
fn buffer_and_adapters_preserve_backpressure_flush_and_response_order() {
    let build = |use_macro| {
        let c = Circuit::with_ports("Bridge", &BridgeIo::ports());
        let io = BridgeIo::bind(&c);
        {
            let _domain = c.enter_domain(io.domain().unwrap());
            let buffer = Buffer::ro(Slice).flush_on(io.flush);
            if use_macro {
                link!(io.memory := WidenUser := RoToRw := buffer := io.fetch);
            } else {
                io.fetch
                    .via(buffer)
                    .via(RoToRw)
                    .via(WidenUser)
                    .to(io.memory);
            }
        }
        assert!(c.verify());
        c
    };
    let c = build(true);
    assert_eq!(c.mlir(), build(false).mlir());
    let top = &c.trace().modules["Bridge"];
    assert!(top.signals.contains_key("memory_valid"));
    assert_eq!(top.instances.len(), 2);
    nzea_test::simulate(&c, "Bridge", BRIDGE_TB);
}

#[test]
#[should_panic(expected = "RoToRw requires a read-only input")]
fn duplicate_conversion_is_rejected() {
    let c = Circuit::with_ports("Bridge", &BridgeIo::ports());
    let io = BridgeIo::bind(&c);
    link!(io.memory := WidenUser := RoToRw := RoToRw := io.fetch);
}

#[test]
fn shared_crossbar_binds_aliases_and_optional_ports_by_direction() {
    bundle! {
        struct Ports(shape: LiteBusShape, with_uart: bool) {
            source as "cpu": Flipped(LiteBus(shape)),
            ram: LiteBus(shape),
            #[when(with_uart)]
            uart: LiteBus(shape),
        }
    }
    let c = Circuit::with_ports("Bridge", &BridgeIo::ports());
    let io = BridgeIo::bind(&c);
    let _domain = c.enter_domain(io.domain().unwrap());
    let map = AddressMap::new(
        vec![MasterPort::new("cpu", 6, 1, true)],
        vec![SlavePort::new(
            "ram",
            AddrRange::new(0, 4096),
            SlaveKind::Memory,
            1,
        )],
    );
    let fabric = LiteBusCrossbar::new(map, 32, 1);
    let xbar = Ports::bind_nexus(&fabric.instantiate_nexus(&c));
    assert!(xbar.uart.is_none());
    link! {
        xbar.source := WidenUser := RoToRw := io.fetch;
        io.memory := xbar.ram;
    }
    let instances = &c.trace().modules["Bridge"].instances;
    assert_eq!(instances["xbar"], "LiteBusCrossbar");
    assert_eq!(instances.len(), 3);
    nzea_test::lower(&c, "Bridge");
}

const BRIDGE_TB: &str = r#"
module tb;
  bit clock, reset_n, flush, send, accept, reply, take;
  always #5 clock = !clock;
  wire ready, valid, response_ready, response_valid;
  wire [31:0] addr, data, wdata;
  wire [5:0] user_out;
  wire [3:0] user_in, strb;
  wire id_out, id_in, wen;
  logic [31:0] payload;
  Bridge dut(
    .clock(clock), .reset_n(reset_n), .flush(flush),
    .fetch_req_valid(send), .fetch_req_ready(ready),
    .fetch_req_bits_addr(32'h1234), .fetch_req_bits_user(4'hb), .fetch_req_bits_id(1'b1),
    .memory_req_valid(valid), .memory_req_ready(accept),
    .memory_req_bits_addr(addr), .memory_req_bits_user(user_out), .memory_req_bits_id(id_out),
    .memory_req_bits_wen(wen), .memory_req_bits_wstrb(strb), .memory_req_bits_wdata(wdata),
    .memory_resp_valid(reply), .memory_resp_ready(response_ready),
    .memory_resp_bits_data(payload), .memory_resp_bits_user(6'h3d), .memory_resp_bits_id(1'b1),
    .fetch_resp_valid(response_valid), .fetch_resp_ready(take),
    .fetch_resp_bits_data(data), .fetch_resp_bits_user(user_in), .fetch_resp_bits_id(id_in));
  initial begin
    repeat (2) @(negedge clock);
    reset_n = 1;
    send = 1;
    @(negedge clock);
    if (ready !== 0 || valid !== 1 || addr !== 32'h1234 || user_out !== 6'h0b || id_out !== 1)
      $fatal(1, "stalled read request");
    if ({wen, strb, wdata} !== 37'b0) $fatal(1, "write fields");
    send = 0;
    flush = 1;
    @(negedge clock);
    if (valid !== 0 || ready !== 1) $fatal(1, "flush");
    flush = 0;
    send = 1;
    @(negedge clock);
    if (valid !== 1) $fatal(1, "refill");
    send = 0;
    accept = 1;
    @(negedge clock);
    if (valid !== 0) $fatal(1, "accept");
    reply = 1;
    payload = 32'h123;
    @(negedge clock);
    payload = 32'h456;
    @(negedge clock);
    if (response_ready !== 0 || response_valid !== 1 || data !== 32'h123 ||
        user_in !== 4'hd || id_in !== 1) $fatal(1, "response queue");
    reply = 0;
    take = 1;
    @(negedge clock);
    if (response_ready !== 1 || response_valid !== 1 || data !== 32'h456) $fatal(1, "second response");
    @(negedge clock);
    if (response_valid !== 0) $fatal(1, "drain");
    $display("BEHAVIOR_PASS bridge");
    $finish;
  end
endmodule
"#;
