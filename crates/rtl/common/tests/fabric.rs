use nzea::{
    Circuit, Generator,
    Type::{Bool, Clock},
    interface, link,
};
use nzea_test::simulate;
use rtl_common::fabric::{
    AddrRange, AddressMap, Buffer, BufferPolicy, LiteBus, LiteBusCrossbar, LiteBusRoToRw,
    LiteBusRoToRwIo, LiteBusShape, LiteBusUserWiden, MasterPort, SlaveKind, SlavePort, buffered_ro,
    buffered_rw,
};

fn map() -> AddressMap {
    AddressMap::new(
        vec![
            MasterPort::new("ibus", 20, 1, true),
            MasterPort::new("dbus", 24, 1, false),
        ],
        vec![
            SlavePort::new(
                "ram",
                AddrRange::new(0x8000_0000, 0x0800_0000),
                SlaveKind::Memory,
                2,
            ),
            SlavePort::new("uart", AddrRange::new(0x1000_0000, 8), SlaveKind::Mmio, 1),
        ],
    )
}

fn wide_map() -> AddressMap {
    AddressMap::new(
        vec![
            MasterPort::new("ibus", 20, 2, true),
            MasterPort::new("dbus", 24, 2, false),
        ],
        vec![
            SlavePort::new(
                "ram",
                AddrRange::new(0x8000_0000, 0x0800_0000),
                SlaveKind::Memory,
                2,
            ),
            SlavePort::new("uart", AddrRange::new(0x1000_0000, 8), SlaveKind::Mmio, 1),
        ],
    )
}

#[test]
fn crossbar_fetch_bypass_and_illegal_device_access() {
    let design = LiteBusCrossbar::new(map(), 32, 2).elaborate();
    simulate(&design, LiteBusCrossbar::NAME, FETCH_BYPASS_TB);
}

#[test]
fn crossbar_round_robin_backpressure_and_illegal_data_access() {
    let design = LiteBusCrossbar::new(wide_map(), 32, 2).elaborate();
    simulate(&design, LiteBusCrossbar::NAME, CONCURRENCY_TB);
}

fn multi_bank_map() -> AddressMap {
    AddressMap::new(
        vec![
            MasterPort::new("ibus", 4, 1, true),
            MasterPort::new("dbus", 4, 1, false),
        ],
        vec![
            SlavePort::new(
                "ram0",
                AddrRange::new(0x8000_0000, 0x1000),
                SlaveKind::Memory,
                2,
            ),
            SlavePort::new(
                "ram1",
                AddrRange::new(0x9000_0000, 0x1000),
                SlaveKind::Memory,
                2,
            ),
        ],
    )
}

#[test]
fn crossbar_fetch_switches_banks_only_after_responses_buffer() {
    let design = LiteBusCrossbar::new(multi_bank_map(), 32, 2).elaborate();
    simulate(&design, LiteBusCrossbar::NAME, MULTI_BANK_TB);
}

#[test]
fn ro_buffer_skid_backpressure_and_flush() {
    let design = RoPipe {
        policy: BufferPolicy::Skid,
    }
    .elaborate();
    simulate(&design, RoPipe::NAME, RO_BUFFER_TB);
}

#[test]
fn ro_buffer_slice_backpressure_and_flush() {
    let design = RoPipe {
        policy: BufferPolicy::Slice,
    }
    .elaborate();
    simulate(&design, RoPipe::NAME, RO_SLICE_TB);
}

#[test]
fn buffers_inherit_far_bus_names_for_requests_and_responses() {
    interface! {
        struct Buses() {
            clock: Input(Clock),
            reset: Input(Bool),
            front: Input(LiteBus(LiteBusShape::ibus(32))),
            back: Input(LiteBus(LiteBusShape::dbus(32))),
            read as "fetch": Output(LiteBus(LiteBusShape::ibus(32))),
            write as "memory": Output(LiteBus(LiteBusShape::dbus(32))),
        }
    }
    let c = Circuit::with_ports("Buffers", &Buses::ports());
    let io = Buses::bind(&c);
    let domain = c.domain(io.clock, io.reset);
    buffered_ro(domain, BufferPolicy::Skid, None, io.front, io.read);
    buffered_rw(domain, BufferPolicy::Skid, io.back, *io.write);
    let signals = &c.trace().modules["Buffers"].signals;
    for name in ["fetch_head_valid", "fetch_wr_ptr", "memory_head_valid"] {
        assert_eq!(signals[name].rtl, name);
    }
    assert_eq!(signals["fetch_slot0.data"].rtl, "fetch_slot0_data");
    assert_eq!(signals["memory_head.wdata"].rtl, "memory_head_wdata");
    assert_eq!(c.unique_signal_name("next"), "next");
    assert!(c.verify());
}

#[test]
fn lite_bus_write_fields_follow_the_port_shape() {
    let design = LiteBusRoToRw::new(32, 4, 2).elaborate();
    let io = LiteBusRoToRwIo::bind(&design);
    let read = io.ro.req.bits;
    let write = io.rw.req.bits;
    assert_eq!(read.addr.width(), 32);
    assert!(read.wdata.is_none() && read.wen.is_none() && read.wstrb.is_none());
    assert_eq!(write.wdata().width(), 32);
    assert_eq!(write.wen().width(), 1);
    assert_eq!(write.wstrb().width(), 4);
    let trace = design.trace();
    let signals = &trace.modules[LiteBusRoToRw::NAME].signals;
    assert!(!signals.contains_key("ro.req.bits.wdata"));
    assert_eq!(signals["rw.req.bits.wdata"].width, 32);
}

#[test]
fn ro_to_rw_passes_handshake_and_clears_write_fields() {
    let design = LiteBusRoToRw::new(32, 4, 2).elaborate();
    simulate(&design, LiteBusRoToRw::NAME, RO_TO_RW_TB);
}

#[test]
fn user_widen_pads_request_and_truncates_response() {
    let design = LiteBusUserWiden::new(32, 2, 5, 1).elaborate();
    simulate(&design, LiteBusUserWiden::NAME, USER_WIDEN_TB);
}

interface! {
    struct RoPipeIo(width: u32, user: u32, id: u32) {
        #[clock]
        clock: Input(Clock),
        #[reset(active_low)]
        reset_n: Input(Bool),
        flush: Input(Bool),
        near: Input(LiteBus(LiteBusShape::new(width, user, id, false))),
        far: Output(LiteBus(LiteBusShape::new(width, user, id, false))),
    }
}

struct RoPipe {
    policy: BufferPolicy,
}

impl Generator for RoPipe {
    const NAME: &'static str = "RoPipe";
    type Io<'a> = RoPipeIo<'a>;

    fn parameters(&self) -> (u32, u32, u32) {
        (32, 4, 4)
    }

    fn architecture<'a>(&self, _: &'a Circuit, io: Self::Io<'a>) {
        link!(io.far := Buffer::ro(self.policy).flush_on(io.flush) := io.near);
    }
}

const MULTI_BANK_TB: &str = r#"
module tb;
  bit clock, reset_n, fReq, fTake;
  logic [31:0] fAddr;
  always #5 clock = !clock;
  wire fReady, fValid;
  wire [31:0] fData;
  wire [3:0] fRespUser;
  wire fRespId;
  wire r0ReqValid, r1ReqValid, r0RespReady, r1RespReady;
  bit r0ReqReady, r1ReqReady, r0RespValid, r1RespValid;
  logic [31:0] r0RespData, r1RespData;
  logic [3:0] r0RespUser, r1RespUser;
  logic r0RespId, r1RespId;

  LiteBusCrossbar dut(
    .clock(clock), .reset_n(reset_n),
    .ins_0_req_valid(fReq), .ins_0_req_ready(fReady),
    .ins_0_req_bits_addr(fAddr), .ins_0_req_bits_wdata(32'b0),
    .ins_0_req_bits_wen(1'b0), .ins_0_req_bits_wstrb(4'b0),
    .ins_0_req_bits_user(4'b0), .ins_0_req_bits_id(1'b0),
    .ins_0_resp_valid(fValid), .ins_0_resp_ready(fTake),
    .ins_0_resp_bits_data(fData), .ins_0_resp_bits_user(fRespUser),
    .ins_0_resp_bits_id(fRespId),
    .ins_1_req_valid(1'b0), .ins_1_req_ready(),
    .ins_1_req_bits_addr(32'b0), .ins_1_req_bits_wdata(32'b0),
    .ins_1_req_bits_wen(1'b0), .ins_1_req_bits_wstrb(4'b0),
    .ins_1_req_bits_user(4'b0), .ins_1_req_bits_id(1'b0),
    .ins_1_resp_valid(), .ins_1_resp_ready(1'b0),
    .ins_1_resp_bits_data(), .ins_1_resp_bits_user(), .ins_1_resp_bits_id(),
    .outs_0_req_valid(r0ReqValid), .outs_0_req_ready(r0ReqReady),
    .outs_0_resp_valid(r0RespValid), .outs_0_resp_ready(r0RespReady),
    .outs_0_resp_bits_data(r0RespData), .outs_0_resp_bits_user(r0RespUser),
    .outs_0_resp_bits_id(r0RespId),
    .outs_1_req_valid(r1ReqValid), .outs_1_req_ready(r1ReqReady),
    .outs_1_resp_valid(r1RespValid), .outs_1_resp_ready(r1RespReady),
    .outs_1_resp_bits_data(r1RespData), .outs_1_resp_bits_user(r1RespUser),
    .outs_1_resp_bits_id(r1RespId));

  initial begin
    fReq = 0; fTake = 0; fAddr = 0;
    r0ReqReady = 1; r1ReqReady = 1;
    r0RespValid = 0; r1RespValid = 0;
    r0RespData = 0; r0RespUser = 0; r0RespId = 0;
    r1RespData = 0; r1RespUser = 0; r1RespId = 0;
    reset_n = 0;
    repeat (2) @(negedge clock);
    reset_n = 1;

    @(negedge clock);
    fReq = 1; fAddr = 32'h80000000;
    @(posedge clock);
    if ({fReady, r0ReqValid, r1ReqValid} !== 3'b110)
      $fatal(1, "bank0 request at %t", $time);
    @(negedge clock);
    fAddr = 32'h90000000;
    @(posedge clock);
    if ({fReady, r0ReqValid, r1ReqValid} !== 3'b000)
      $fatal(1, "bank switch before response buffered at %t", $time);
    @(negedge clock);
    r0RespValid = 1; r0RespData = 32'haaaa0001;
    r0RespUser = 4'h5; r0RespId = 1;
    @(posedge clock);
    if ({fValid, fData} !== {1'b1, 32'haaaa0001} || fReady !== 1'b0)
      $fatal(1, "bank0 response hold at %t", $time);
    if (r0RespReady !== 1'b1) $fatal(1, "bank0 slave ready at %t", $time);
    @(negedge clock);
    r0RespValid = 0;
    @(posedge clock);
    if ({fReady, r1ReqValid, r0ReqValid} !== 3'b110)
      $fatal(1, "bank switch after response at %t", $time);
    if ({fValid, fData, fRespUser, fRespId} !== {1'b1, 32'haaaa0001, 4'h5, 1'b1})
      $fatal(1, "buffered bank0 response at %t", $time);
    @(negedge clock);
    fReq = 0; fTake = 1;
    r1RespValid = 1; r1RespData = 32'hbbbb0002;
    r1RespUser = 4'h6; r1RespId = 0;
    @(posedge clock);
    if ({fValid, fData} !== {1'b1, 32'haaaa0001} || r1RespReady !== 1'b1)
      $fatal(1, "bank1 response behind bank0 at %t", $time);
    @(negedge clock);
    r1RespValid = 0;
    @(posedge clock);
    if ({fValid, fData, fRespUser, fRespId} !== {1'b1, 32'hbbbb0002, 4'h6, 1'b0})
      $fatal(1, "bank1 response after bank0 at %t", $time);
    @(posedge clock);
    if (fValid !== 1'b0) $fatal(1, "fetch response duplicate at %t", $time);
    $display("BEHAVIOR_PASS multi_bank_fetch");
    $finish;
  end
endmodule
"#;

const RO_BUFFER_TB: &str = r#"
module tb;
  bit clock, reset_n, flush, issue, accept, reply, take;
  always #5 clock = !clock;
  logic [39:0] request = 40'h123456789a, response = 40'hfedcba9876;
  wire reqReady, reqValid, respReady, respValid;
  wire [39:0] reqOut, respOut;

  RoPipe dut(
    .clock(clock), .reset_n(reset_n), .flush(flush),
    .near_req_valid(issue), .near_req_ready(reqReady),
    .near_req_bits_addr(request[39:8]), .near_req_bits_user(request[7:4]),
    .near_req_bits_id(request[3:0]),
    .far_req_valid(reqValid), .far_req_ready(accept),
    .far_req_bits_addr(reqOut[39:8]), .far_req_bits_user(reqOut[7:4]),
    .far_req_bits_id(reqOut[3:0]),
    .far_resp_valid(reply), .far_resp_ready(respReady),
    .far_resp_bits_data(response[39:8]), .far_resp_bits_user(response[7:4]),
    .far_resp_bits_id(response[3:0]),
    .near_resp_valid(respValid), .near_resp_ready(take),
    .near_resp_bits_data(respOut[39:8]), .near_resp_bits_user(respOut[7:4]),
    .near_resp_bits_id(respOut[3:0]));

  logic [39:0] requests[$], responses[$];
  logic [39:0] consumed;

  task automatic step(input bit sendReq, getReq, sendResp, getResp, redirect);
    @(negedge clock);
    reset_n = 1;
    {issue, accept, reply, take, flush} = {sendReq, getReq, sendResp, getResp, redirect};
    @(posedge clock);
    if (reqReady !== (requests.size() < 2) || reqValid !== (requests.size() > 0))
      $fatal(1, "request handshake at %t", $time);
    if (reqValid && reqOut !== requests[0]) $fatal(1, "request order at %t", $time);
    if (reqValid && accept) consumed = requests.pop_front();
    if (issue && reqReady) requests.push_back(request);
    if (flush) requests.delete();

    if (respReady !== (responses.size() < 2)) $fatal(1, "response ready at %t", $time);
    if (reply && respReady) responses.push_back(response);
    if (respValid !== (responses.size() > 0)) $fatal(1, "response valid at %t", $time);
    if (respValid && respOut !== responses[0]) $fatal(1, "response order at %t", $time);
    if (respValid && take) consumed = responses.pop_front();

    #1;
    request += 40'h1014215331;
    response += 40'h42316712a3;
  endtask

  initial begin
    bit [31:0] rng = 32'h8d97f6ab;
    issue = 0; accept = 0; reply = 0; take = 0; flush = 0;
    reset_n = 0;
    repeat (2) @(posedge clock);
    step(1, 0, 1, 1, 0);
    step(1, 0, 1, 0, 0);
    step(1, 0, 1, 0, 0);
    step(1, 1, 1, 1, 1);
    step(1, 1, 1, 1, 0);
    step(1, 1, 0, 1, 0);
    for (int i = 0; i < 1024; i++) begin
      step(i[0], i[1], i[2], i[3], i[4]);
      step(i[5], i[6], i[7], i[8], i[9]);
    end
    step(1, 0, 1, 0, 0);
    step(1, 0, 1, 0, 0);
    @(negedge clock);
    reset_n = 0;
    @(posedge clock);
    requests.delete();
    responses.delete();
    step(0, 1, 0, 1, 0);
    repeat (4096) begin
      rng = {rng[30:0], rng[31] ^ rng[21] ^ rng[1] ^ rng[0]};
      step(rng[2], rng[9], rng[14], rng[17], &rng[31:28]);
    end
    repeat (3) step(0, 1, 0, 1, 0);
    $display("BEHAVIOR_PASS ro_buffer_skid");
    $finish;
  end
endmodule
"#;

const RO_SLICE_TB: &str = r#"
module tb;
  bit clock, reset_n, flush, issue, accept, reply, take;
  always #5 clock = !clock;
  logic [39:0] request = 40'h123456789a, response = 40'hfedcba9876;
  wire reqReady, reqValid, respReady, respValid;
  wire [39:0] reqOut, respOut;

  RoPipe dut(
    .clock(clock), .reset_n(reset_n), .flush(flush),
    .near_req_valid(issue), .near_req_ready(reqReady),
    .near_req_bits_addr(request[39:8]), .near_req_bits_user(request[7:4]),
    .near_req_bits_id(request[3:0]),
    .far_req_valid(reqValid), .far_req_ready(accept),
    .far_req_bits_addr(reqOut[39:8]), .far_req_bits_user(reqOut[7:4]),
    .far_req_bits_id(reqOut[3:0]),
    .far_resp_valid(reply), .far_resp_ready(respReady),
    .far_resp_bits_data(response[39:8]), .far_resp_bits_user(response[7:4]),
    .far_resp_bits_id(response[3:0]),
    .near_resp_valid(respValid), .near_resp_ready(take),
    .near_resp_bits_data(respOut[39:8]), .near_resp_bits_user(respOut[7:4]),
    .near_resp_bits_id(respOut[3:0]));

  initial begin
    issue = 0; accept = 0; reply = 0; take = 0; flush = 0;
    reset_n = 0;
    repeat (2) @(negedge clock);
    reset_n = 1;
    #1;
    if (reqReady !== 1'b1 || reqValid !== 1'b0) $fatal(1, "slice initial at %t", $time);

    issue = 1; request = 40'h1122334455;
    @(posedge clock);
    if (reqReady !== 1'b1 || reqValid !== 1'b0) $fatal(1, "slice capture at %t", $time);
    @(negedge clock);
    issue = 0; accept = 0;
    @(posedge clock);
    if (reqValid !== 1'b1 || reqOut !== 40'h1122334455 || reqReady !== 1'b0)
      $fatal(1, "slice hold at %t", $time);
    @(negedge clock);
    accept = 1;
    @(posedge clock);
    if (reqValid !== 1'b1 || reqReady !== 1'b1) $fatal(1, "slice release at %t", $time);
    @(negedge clock);
    accept = 0;
    @(posedge clock);
    if (reqValid !== 1'b0) $fatal(1, "slice drain at %t", $time);

    @(negedge clock);
    issue = 1; request = 40'h5566778899;
    @(posedge clock);
    @(negedge clock);
    issue = 0; flush = 1;
    #1;
    if (reqValid !== 1'b0) $fatal(1, "slice flush masks valid at %t", $time);
    @(posedge clock);
    @(negedge clock);
    flush = 0;
    @(posedge clock);
    if (reqValid !== 1'b0) $fatal(1, "slice flush clears at %t", $time);

    @(negedge clock);
    reply = 1; response = 40'haabbccddee; take = 0;
    #1;
    if (respValid !== 1'b1 || respOut !== 40'haabbccddee || respReady !== 1'b1)
      $fatal(1, "slice response bypass at %t", $time);
    @(posedge clock);
    @(negedge clock);
    reply = 1; response = 40'h0102030405;
    @(posedge clock);
    @(negedge clock);
    reply = 0;
    @(posedge clock);
    if (respReady !== 1'b0 || respValid !== 1'b1 || respOut !== 40'haabbccddee)
      $fatal(1, "slice response backpressure at %t", $time);
    @(negedge clock);
    take = 1;
    @(posedge clock);
    if (respValid !== 1'b1 || respOut !== 40'haabbccddee)
      $fatal(1, "slice response head at %t", $time);
    @(posedge clock);
    if (respValid !== 1'b1 || respOut !== 40'h0102030405)
      $fatal(1, "slice response second at %t", $time);
    @(posedge clock);
    if (respValid !== 1'b0) $fatal(1, "slice response drain at %t", $time);
    $display("BEHAVIOR_PASS ro_buffer_slice");
    $finish;
  end
endmodule
"#;

const CONCURRENCY_TB: &str = r#"
module tb;
  bit clock, reset_n;
  always #5 clock = !clock;

  bit fReq, fTake;
  logic [31:0] fAddr;
  logic [23:0] fUser;
  logic [1:0] fId;
  wire fReady, fValid;
  wire [31:0] fData;
  wire [23:0] fRespUser;
  wire [1:0] fRespId;

  bit dReq, dTake, dWen;
  logic [31:0] dAddr, dWdata;
  logic [3:0] dWstrb;
  logic [23:0] dUser;
  logic [1:0] dId;
  wire dReady, dValid;
  wire [31:0] dData;
  wire [23:0] dRespUser;
  wire [1:0] dRespId;

  bit rReqReady, rRespValid;
  logic [31:0] rRespData;
  logic [23:0] rRespUser;
  logic [1:0] rRespId;
  wire rReqValid, rReqWen, rRespReady;
  wire [31:0] rReqAddr, rReqWdata;
  wire [3:0] rReqWstrb;
  wire [23:0] rReqUser;
  wire [1:0] rReqId;

  bit uReqReady;
  wire uReqValid, uRespReady;

  LiteBusCrossbar dut(
    .clock(clock), .reset_n(reset_n),
    .ins_0_req_valid(fReq), .ins_0_req_ready(fReady),
    .ins_0_req_bits_addr(fAddr), .ins_0_req_bits_wdata(32'b0),
    .ins_0_req_bits_wen(1'b0), .ins_0_req_bits_wstrb(4'b0),
    .ins_0_req_bits_user(fUser), .ins_0_req_bits_id(fId),
    .ins_0_resp_valid(fValid), .ins_0_resp_ready(fTake),
    .ins_0_resp_bits_data(fData), .ins_0_resp_bits_user(fRespUser),
    .ins_0_resp_bits_id(fRespId),
    .ins_1_req_valid(dReq), .ins_1_req_ready(dReady),
    .ins_1_req_bits_addr(dAddr), .ins_1_req_bits_wdata(dWdata),
    .ins_1_req_bits_wen(dWen), .ins_1_req_bits_wstrb(dWstrb),
    .ins_1_req_bits_user(dUser), .ins_1_req_bits_id(dId),
    .ins_1_resp_valid(dValid), .ins_1_resp_ready(dTake),
    .ins_1_resp_bits_data(dData), .ins_1_resp_bits_user(dRespUser),
    .ins_1_resp_bits_id(dRespId),
    .outs_0_req_valid(rReqValid), .outs_0_req_ready(rReqReady),
    .outs_0_req_bits_addr(rReqAddr), .outs_0_req_bits_wdata(rReqWdata),
    .outs_0_req_bits_wen(rReqWen), .outs_0_req_bits_wstrb(rReqWstrb),
    .outs_0_req_bits_user(rReqUser), .outs_0_req_bits_id(rReqId),
    .outs_0_resp_valid(rRespValid), .outs_0_resp_ready(rRespReady),
    .outs_0_resp_bits_data(rRespData), .outs_0_resp_bits_user(rRespUser),
    .outs_0_resp_bits_id(rRespId),
    .outs_1_req_valid(uReqValid), .outs_1_req_ready(uReqReady),
    .outs_1_resp_valid(1'b0), .outs_1_resp_ready(uRespReady),
    .outs_1_resp_bits_data(32'b0), .outs_1_resp_bits_user(24'b0),
    .outs_1_resp_bits_id(2'b0));

  task automatic clear_requests;
    begin
      fReq = 0; dReq = 0;
    end
  endtask

  initial begin
    fReq = 0; dReq = 0; fTake = 0; dTake = 0;
    fAddr = 0; fUser = 0; fId = 0;
    dAddr = 0; dWdata = 0; dWen = 0; dWstrb = 0; dUser = 0; dId = 0;
    rReqReady = 1; rRespValid = 0; rRespData = 0; rRespUser = 0; rRespId = 0;
    uReqReady = 1;
    reset_n = 0;
    repeat (2) @(negedge clock);
    reset_n = 1;

    @(negedge clock);
    fReq = 1; fAddr = 32'h80000000; fUser = 24'h100001; fId = 2'd1; fTake = 1;
    dReq = 1; dAddr = 32'h80000004; dWdata = 32'hdeadbeef; dWen = 1;
    dWstrb = 4'hf; dUser = 24'h200002; dId = 2'd2; dTake = 1;
    @(posedge clock);
    if ({fReady, dReady, rReqValid, uReqValid} !== 4'b1010 ||
        rReqAddr !== 32'h80000000 || rReqWen !== 1'b0 ||
        rReqUser !== 24'h100001 || rReqId !== 2'd1)
      $fatal(1, "first arbitration at %t", $time);
    @(posedge clock);
    if ({fReady, dReady, rReqValid} !== 3'b011 ||
        rReqAddr !== 32'h80000004 || rReqWdata !== 32'hdeadbeef ||
        rReqWen !== 1'b1 || rReqWstrb !== 4'hf ||
        rReqUser !== 24'h200002 || rReqId !== 2'd2)
      $fatal(1, "second arbitration at %t", $time);
    @(negedge clock);
    clear_requests();
    @(posedge clock);
    if (rReqValid !== 1'b0) $fatal(1, "idle slave request at %t", $time);

    @(negedge clock);
    rRespValid = 1; rRespData = 32'h11111111;
    rRespUser = 24'h0a0a0a; rRespId = 2'd0; fTake = 0; dTake = 0;
    @(posedge clock);
    if ({fValid, dValid, fReady, dReady} !== 4'b1000)
      $fatal(1, "fetch bypass expected at %t", $time);
    if ({fData, fRespUser, fRespId} !== {32'h11111111, 24'h0a0a0a, 2'd0})
      $fatal(1, "fetch bypass payload at %t", $time);
    if (rRespReady !== 1'b1) $fatal(1, "fetch bypass slave ready at %t", $time);

    @(negedge clock);
    rRespValid = 1; rRespData = 32'h22222222;
    rRespUser = 24'h0b0b0b; rRespId = 2'd3;
    @(posedge clock);
    if ({fValid, dValid} !== 2'b10 || fData !== 32'h11111111)
      $fatal(1, "fetch capture at %t", $time);
    if (dValid !== 1'b0) $fatal(1, "data bypassed a register at %t", $time);
    if (rRespReady !== 1'b1) $fatal(1, "data slave ready at %t", $time);

    @(negedge clock);
    rRespValid = 0;
    @(posedge clock);
    if ({fValid, dValid} !== 2'b11)
      $fatal(1, "buffered responses at %t", $time);
    if ({fData, fRespUser, fRespId} !== {32'h11111111, 24'h0a0a0a, 2'd0})
      $fatal(1, "buffered fetch payload at %t", $time);
    if ({dData, dRespUser, dRespId} !== {32'h22222222, 24'h0b0b0b, 2'd3})
      $fatal(1, "buffered data payload at %t", $time);
    if (rRespReady !== 1'b0) $fatal(1, "stray slave response consumed at %t", $time);

    @(negedge clock);
    fTake = 1; dTake = 1;
    @(posedge clock);
    if ({fValid, dValid} !== 2'b11)
      $fatal(1, "response readiness at %t", $time);
    @(posedge clock);
    if ({fValid, dValid} !== 2'b00)
      $fatal(1, "response drain at %t", $time);

    @(negedge clock);
    dTake = 0; fTake = 1;
    dReq = 1; dAddr = 32'h80000008; dWen = 0; dWstrb = 0;
    dUser = 24'h300001; dId = 2'd1;
    @(posedge clock);
    if ({dReady, rReqValid} !== 2'b11) $fatal(1, "outstanding first at %t", $time);
    @(posedge clock);
    if ({dReady, rReqValid} !== 2'b11) $fatal(1, "outstanding second at %t", $time);
    @(posedge clock);
    if ({dReady, rReqValid} !== 2'b00) $fatal(1, "master full at %t", $time);
    @(negedge clock);
    dAddr = 32'h20000000; dUser = 24'h400004; dId = 2'd0;
    @(posedge clock);
    if ({dReady, rReqValid, uReqValid} !== 3'b000)
      $fatal(1, "illegal miss while full at %t", $time);

    @(negedge clock);
    dTake = 1;
    rRespValid = 1; rRespData = 32'h33333333;
    rRespUser = 24'h0c0c0c; rRespId = 2'd1;
    @(posedge clock);
    if ({dReady, rReqValid} !== 2'b00) $fatal(1, "drain start full at %t", $time);
    if (rRespReady !== 1'b1) $fatal(1, "drain start slave ready at %t", $time);
    @(negedge clock);
    rRespData = 32'h44444444; rRespUser = 24'h0d0d0d; rRespId = 2'd2;
    @(posedge clock);
    if ({dValid, dData, dRespUser, dRespId} !== {1'b1, 32'h33333333, 24'h0c0c0c, 2'd1})
      $fatal(1, "drain first reply at %t", $time);
    if ({dReady, rReqValid} !== 2'b00) $fatal(1, "drain middle full at %t", $time);
    if (rRespReady !== 1'b1) $fatal(1, "drain second slave ready at %t", $time);
    @(negedge clock);
    rRespValid = 0;
    @(posedge clock);
    if ({dValid, dData, dRespUser, dRespId} !== {1'b1, 32'h44444444, 24'h0d0d0d, 2'd2})
      $fatal(1, "drain second reply at %t", $time);
    if ({dReady, rReqValid, uReqValid} !== 3'b100)
      $fatal(1, "illegal miss accepted at %t", $time);
    @(negedge clock);
    dReq = 0;
    @(posedge clock);
    if ({dValid, dData, dRespUser, dRespId} !== {1'b1, 32'h0, 24'h400004, 2'd0})
      $fatal(1, "illegal miss reply at %t", $time);
    @(posedge clock);
    if (dValid !== 1'b0) $fatal(1, "illegal miss duplicate at %t", $time);
    $display("BEHAVIOR_PASS concurrency");
    $finish;
  end
endmodule
"#;

const RO_TO_RW_TB: &str = r#"
module tb;
  bit roReqValid, roRespReady, rwReqReady, rwRespValid;
  logic [31:0] roAddr;
  logic [3:0] roUser, rwRespUser;
  logic [1:0] roId, rwRespId;
  logic [31:0] rwRespData;
  wire roReqReady, roRespValid, rwReqValid, rwRespReady;
  wire [31:0] roRespData, rwAddr;
  wire [3:0] roRespUser, rwUser;
  wire [1:0] roRespId, rwId;
  wire [31:0] rwData;
  wire rwWen;
  wire [3:0] rwWstrb;

  LiteBusROToRW dut(
    .ro_req_valid(roReqValid), .ro_req_ready(roReqReady),
    .ro_req_bits_addr(roAddr), .ro_req_bits_user(roUser), .ro_req_bits_id(roId),
    .ro_resp_valid(roRespValid), .ro_resp_ready(roRespReady),
    .ro_resp_bits_data(roRespData), .ro_resp_bits_user(roRespUser),
    .ro_resp_bits_id(roRespId),
    .rw_req_valid(rwReqValid), .rw_req_ready(rwReqReady),
    .rw_req_bits_addr(rwAddr), .rw_req_bits_wdata(rwData),
    .rw_req_bits_wen(rwWen), .rw_req_bits_wstrb(rwWstrb),
    .rw_req_bits_user(rwUser), .rw_req_bits_id(rwId),
    .rw_resp_valid(rwRespValid), .rw_resp_ready(rwRespReady),
    .rw_resp_bits_data(rwRespData), .rw_resp_bits_user(rwRespUser),
    .rw_resp_bits_id(rwRespId));

  initial begin
    roReqValid = 1; roAddr = 32'hdeadbeef; roUser = 4'ha; roId = 2'b10;
    rwReqReady = 1; rwRespValid = 0; roRespReady = 0;
    #1;
    if ({roReqReady, rwReqValid, rwWen} !== 3'b110)
      $fatal(1, "ro to rw request handshake");
    if ({rwAddr, rwData, rwWstrb, rwUser, rwId} !== {32'hdeadbeef, 32'h0, 4'h0, 4'ha, 2'b10})
      $fatal(1, "ro to rw request payload");
    rwReqReady = 0;
    #1;
    if (roReqReady !== 1'b0) $fatal(1, "ro to rw ready pass");

    rwRespValid = 1; rwRespData = 32'h12345678; rwRespUser = 4'h5; rwRespId = 2'b11;
    #1;
    if (roRespValid !== 1'b1) $fatal(1, "ro to rw response valid");
    if ({roRespData, roRespUser, roRespId} !== {32'h12345678, 4'h5, 2'b11})
      $fatal(1, "ro to rw response payload");
    if (rwRespReady !== 1'b0) $fatal(1, "ro to rw response ready low");
    roRespReady = 1;
    #1;
    if (rwRespReady !== 1'b1) $fatal(1, "ro to rw response ready high");
    roRespReady = 0;
    $display("BEHAVIOR_PASS ro_to_rw");
    $finish;
  end
endmodule
"#;

const USER_WIDEN_TB: &str = r#"
module tb;
  bit nReqValid, nRespReady, wReqReady, wRespValid;
  logic [31:0] nAddr, nWdata;
  logic nWen;
  logic [3:0] nWstrb;
  logic [1:0] nUser;
  logic nId;
  logic [31:0] wRespData;
  logic [4:0] wRespUser;
  logic wRespId;
  wire nReqReady, wReqValid, nRespValid;
  wire [31:0] nRespData, wAddr, wWdata;
  wire [1:0] nRespUser;
  wire [3:0] wWstrb;
  wire wWen, wRespReady, wId;
  wire [4:0] wUser;
  wire nRespId;

  LiteBusUserWiden dut(
    .narrow_req_valid(nReqValid), .narrow_req_ready(nReqReady),
    .narrow_req_bits_addr(nAddr), .narrow_req_bits_wdata(nWdata),
    .narrow_req_bits_wen(nWen), .narrow_req_bits_wstrb(nWstrb),
    .narrow_req_bits_user(nUser), .narrow_req_bits_id(nId),
    .narrow_resp_valid(nRespValid), .narrow_resp_ready(nRespReady),
    .narrow_resp_bits_data(nRespData), .narrow_resp_bits_user(nRespUser),
    .narrow_resp_bits_id(nRespId),
    .wide_req_valid(wReqValid), .wide_req_ready(wReqReady),
    .wide_req_bits_addr(wAddr), .wide_req_bits_wdata(wWdata),
    .wide_req_bits_wen(wWen), .wide_req_bits_wstrb(wWstrb),
    .wide_req_bits_user(wUser), .wide_req_bits_id(wId),
    .wide_resp_valid(wRespValid), .wide_resp_ready(wRespReady),
    .wide_resp_bits_data(wRespData), .wide_resp_bits_user(wRespUser),
    .wide_resp_bits_id(wRespId));

  initial begin
    nReqValid = 1; nAddr = 32'h80000000; nWdata = 32'h12345678;
    nWen = 1; nWstrb = 4'h3; nUser = 2'b10; nId = 1;
    wReqReady = 1; wRespValid = 0; nRespReady = 0;
    #1;
    if ({nReqReady, wReqValid} !== 2'b11 || wWen !== 1'b1)
      $fatal(1, "widen request handshake");
    if ({wAddr, wWdata, wWstrb, wUser, wId} !==
        {32'h80000000, 32'h12345678, 4'h3, 5'b00010, 1'b1})
      $fatal(1, "widen request payload");
    wReqReady = 0;
    #1;
    if (nReqReady !== 1'b0) $fatal(1, "widen request ready");

    wRespValid = 1; wRespData = 32'h87654321; wRespUser = 5'b10110; wRespId = 1;
    #1;
    if (nRespValid !== 1'b1) $fatal(1, "widen response valid");
    if ({nRespData, nRespUser, nRespId} !== {32'h87654321, 2'b10, 1'b1})
      $fatal(1, "widen response payload");
    if (wRespReady !== 1'b0) $fatal(1, "widen response ready low");
    nRespReady = 1;
    #1;
    if (wRespReady !== 1'b1) $fatal(1, "widen response ready high");
    $display("BEHAVIOR_PASS user_widen");
    $finish;
  end
endmodule
"#;

const FETCH_BYPASS_TB: &str = r#"
module tb;
  bit clock, reset_n, fetch, fetchTake, dataReq, ramReply;
  always #5 clock = !clock;

  logic [31:0] fetchAddr = 32'h80000000;
  logic [23:0] fetchUser = 24'h123456;
  logic fetchId = 1'b1;
  logic [31:0] ramData = 32'h11110000;
  logic [23:0] ramUser = 24'h100000;
  logic ramId = 1'b0;
  logic [31:0] dataAddr = 32'h80000000;
  logic [23:0] dataUser = 24'h0;
  logic dataId = 1'b0;

  wire fetchReady, fetchValid, ramReqValid, ramRespReady;
  wire [31:0] fetchData;
  wire [23:0] fetchRespUser;
  wire fetchRespId;
  wire dataReady, dataValid;
  wire [31:0] dataData;
  wire [23:0] dataRespUser;
  wire dataRespId;
  wire uartReqValid, uartRespReady;

  LiteBusCrossbar dut(
    .clock(clock), .reset_n(reset_n),
    .ins_0_req_valid(fetch), .ins_0_req_ready(fetchReady),
    .ins_0_req_bits_addr(fetchAddr), .ins_0_req_bits_wdata(32'b0),
    .ins_0_req_bits_wen(1'b0), .ins_0_req_bits_wstrb(4'b0),
    .ins_0_req_bits_user(fetchUser), .ins_0_req_bits_id(fetchId),
    .ins_0_resp_valid(fetchValid), .ins_0_resp_ready(fetchTake),
    .ins_0_resp_bits_data(fetchData), .ins_0_resp_bits_user(fetchRespUser),
    .ins_0_resp_bits_id(fetchRespId),
    .ins_1_req_valid(dataReq), .ins_1_req_ready(dataReady),
    .ins_1_req_bits_addr(dataAddr), .ins_1_req_bits_wdata(32'b0),
    .ins_1_req_bits_wen(1'b0), .ins_1_req_bits_wstrb(4'b0),
    .ins_1_req_bits_user(dataUser), .ins_1_req_bits_id(dataId),
    .ins_1_resp_valid(dataValid), .ins_1_resp_ready(1'b1),
    .ins_1_resp_bits_data(dataData), .ins_1_resp_bits_user(dataRespUser),
    .ins_1_resp_bits_id(dataRespId),
    .outs_0_req_valid(ramReqValid), .outs_0_req_ready(1'b1),
    .outs_0_resp_valid(ramReply), .outs_0_resp_ready(ramRespReady),
    .outs_0_resp_bits_data(ramData), .outs_0_resp_bits_user(ramUser),
    .outs_0_resp_bits_id(ramId),
    .outs_1_req_valid(uartReqValid), .outs_1_req_ready(1'b1),
    .outs_1_resp_valid(1'b0), .outs_1_resp_ready(uartRespReady),
    .outs_1_resp_bits_data(32'b0), .outs_1_resp_bits_user(24'b0),
    .outs_1_resp_bits_id(1'b0));

  task automatic expect_reply(input [31:0] data, input [23:0] user, input bit id);
    if (fetchValid !== 1'b1) $fatal(1, "fetch response missing at %t", $time);
    if ({fetchData, fetchRespUser, fetchRespId} !== {data, user, id})
      $fatal(1, "fetch response mismatch at %t: data=%h user=%h id=%b", $time, data, user, id);
  endtask

  initial begin
    fetch = 0; fetchTake = 0; dataReq = 0; ramReply = 0;
    reset_n = 0;
    repeat (2) @(negedge clock);
    reset_n = 1;

    fetch = 1; fetchTake = 1; fetchAddr = 32'h80000000;
    @(posedge clock);
    if ({fetchReady, ramReqValid, fetchValid} !== 3'b110)
      $fatal(1, "first fetch handshake at %t", $time);
    for (int i = 0; i < 3; i++) begin
      @(negedge clock);
      ramReply = 1;
      ramData = 32'h11110000 + i;
      ramUser = 24'h100000 + i;
      ramId = i[0];
      fetchAddr += 4;
      @(posedge clock);
      expect_reply(32'h11110000 + i, 24'h100000 + i, i[0]);
      if ({fetchReady, ramReqValid, ramRespReady} !== 3'b111)
        $fatal(1, "fetch stream stalled at %t", $time);
    end
    @(negedge clock);
    fetch = 0; ramReply = 1; ramData = 32'h11110003; ramUser = 24'h100003; ramId = 1;
    @(posedge clock);
    expect_reply(32'h11110003, 24'h100003, 1);
    @(negedge clock);
    ramReply = 0;
    @(posedge clock);
    if (fetchValid !== 0) $fatal(1, "fetch reply duplicated at %t", $time);

    @(negedge clock);
    fetch = 1; fetchTake = 0; fetchAddr = 32'h80000000;
    fetchUser = 24'h200001; fetchId = 0;
    @(posedge clock);
    if (!fetchReady) $fatal(1, "stalled fetch request at %t", $time);
    @(negedge clock);
    fetchAddr = 32'h10000000; fetchUser = 24'h5510ee; fetchId = 1;
    ramReply = 1; ramData = 32'h22220001; ramUser = 24'h200001; ramId = 0;
    @(posedge clock);
    if ({ramRespReady, fetchReady, uartReqValid} !== 3'b100)
      $fatal(1, "miss overtook RAM reply at %t", $time);
    expect_reply(32'h22220001, 24'h200001, 0);
    @(negedge clock);
    ramReply = 0; ramData = 32'hdeadc0de; ramUser = 24'hfedcba; ramId = 1;
    @(posedge clock);
    if ({fetchReady, uartReqValid, ramReqValid} !== 3'b100)
      $fatal(1, "miss not queued behind RAM at %t", $time);
    expect_reply(32'h22220001, 24'h200001, 0);
    @(negedge clock);
    fetch = 0; fetchTake = 1;
    @(posedge clock);
    expect_reply(32'h22220001, 24'h200001, 0);
    @(posedge clock);
    expect_reply(32'h0, 24'h5510ee, 1);
    @(negedge clock);
    fetchTake = 0;
    @(posedge clock);
    if (fetchValid !== 0) $fatal(1, "captured fetch reply duplicated at %t", $time);

    @(negedge clock);
    fetch = 1; fetchTake = 1; fetchAddr = 32'h10000000;
    fetchUser = 24'h5a5a5a; fetchId = 1;
    ramReply = 1; ramData = 32'hffff0000; ramUser = 24'h00d00d; ramId = 0;
    @(posedge clock);
    if ({fetchReady, fetchValid, uartReqValid, ramReqValid} !== 4'b1000)
      $fatal(1, "miss handshake at %t", $time);
    if (ramRespReady !== 0) $fatal(1, "stray RAM reply consumed at %t", $time);
    @(negedge clock);
    fetch = 0; ramData = 32'hcafebabe; ramUser = 24'h0bad0d; ramId = 1;
    @(posedge clock);
    expect_reply(32'h0, 24'h5a5a5a, 1);
    @(negedge clock);
    ramReply = 0;
    @(posedge clock);
    if (fetchValid !== 0) $fatal(1, "miss reply duplicated at %t", $time);

    @(negedge clock);
    fetchTake = 1; fetch = 0; dataReq = 1;
    fetchAddr = 32'h80000000; fetchUser = 24'h0f0f0f; fetchId = 1;
    dataAddr = 32'h80000000; dataUser = 24'h0; dataId = 0;
    @(posedge clock);
    if (!dataReady) $fatal(1, "data request not granted at %t", $time);
    @(negedge clock);
    dataReq = 0; fetch = 1; fetchAddr = 32'h80000004;
    ramReply = 1; ramData = 32'hd1d10001; ramUser = 24'h1d1d1d; ramId = 0;
    @(posedge clock);
    if (fetchValid !== 0) $fatal(1, "data reply leaked to fetch at %t", $time);
    if (!fetchReady) $fatal(1, "second fetch blocked at %t", $time);
    if (!ramRespReady) $fatal(1, "RAM reply blocked at %t", $time);
    @(negedge clock);
    fetch = 0; ramReply = 1; ramData = 32'hd2d20002; ramUser = 24'h2d2d2d; ramId = 1;
    @(posedge clock);
    expect_reply(32'hd2d20002, 24'h2d2d2d, 1);
    if ({dataValid, dataData, dataRespUser, dataRespId} !== {1'b1, 32'hd1d10001, 24'h1d1d1d, 1'b0})
      $fatal(1, "data reply mismatch at %t", $time);
    @(negedge clock);
    ramReply = 0;
    @(posedge clock);
    if (fetchValid !== 0 || dataValid !== 0)
      $fatal(1, "duplicate reply at %t", $time);
    $display("BEHAVIOR_PASS fetch_bypass");
    $finish;
  end
endmodule
"#;
