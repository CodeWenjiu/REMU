// The shared part of every subject: the two bus stand-ins, the step timer, and
// the timer's window decoded off the data bus. Replace `TemplateCore` and the
// adapter around it; keep the port list and the device instances.
//
// The top has no bus ports: the buses are answered by the simulator through
// `bus_read` / `bus_write`, exactly as the compiler's core and tile tops are.
module TemplateSubject(
  input  wire clock,
  input  wire reset
);

  wire resetN = ~reset;

  // The object's native fetch interface.
  wire        instr_req, instr_gnt, instr_rvalid;
  wire [31:0] instr_addr, instr_rdata;

  // The object's native data interface.
  wire        data_req, data_gnt, data_rvalid, data_we;
  wire [3:0]  data_be;
  wire [31:0] data_addr, data_wdata, data_rdata;

  IbusDpiDevice ibus (
    .clock(clock),
    .resetN(resetN),
    .bus_req_valid(instr_req),
    .bus_req_ready(instr_gnt),
    .bus_req_bits_addr(instr_addr),
    .bus_req_bits_user(4'd0),
    .bus_req_bits_id(1'b0),
    .bus_resp_valid(instr_rvalid),
    .bus_resp_ready(1'b1),
    .bus_resp_bits_data(instr_rdata),
    .bus_resp_bits_user(),
    .bus_resp_bits_id()
  );

  // `BenchTimer` sits at 0x0020_0000, size 0x20.
  wire        timer_sel = data_addr[31:5] == 27'd65536;
  wire        timer_req_ready, timer_resp_valid;
  wire [31:0] timer_resp_data;
  reg         timer_pending;

  wire        dbus_req_ready, dbus_resp_valid;
  wire [31:0] dbus_resp_data;

  BusDpiDevice dbus (
    .clock(clock),
    .resetN(resetN),
    .bus_req_valid(data_req & ~timer_sel),
    .bus_req_ready(dbus_req_ready),
    .bus_req_bits_addr(data_addr),
    .bus_req_bits_wdata(data_wdata),
    .bus_req_bits_wen(data_we),
    .bus_req_bits_wstrb(data_be),
    .bus_req_bits_user(4'd0),
    .bus_req_bits_id(1'b0),
    .bus_resp_valid(dbus_resp_valid),
    .bus_resp_ready(1'b1),
    .bus_resp_bits_data(dbus_resp_data),
    .bus_resp_bits_user(),
    .bus_resp_bits_id()
  );

  BenchTimer timer (
    .clock(clock),
    .resetN(resetN),
    .bus_req_valid(data_req & timer_sel),
    .bus_req_ready(timer_req_ready),
    .bus_req_bits_addr(data_addr),
    .bus_req_bits_wdata(data_wdata),
    .bus_req_bits_wen(data_we),
    .bus_req_bits_wstrb(data_be),
    .bus_req_bits_user(4'd0),
    .bus_req_bits_id(1'b0),
    .bus_resp_valid(timer_resp_valid),
    .bus_resp_ready(1'b1),
    .bus_resp_bits_data(timer_resp_data),
    .bus_resp_bits_user(),
    .bus_resp_bits_id()
  );

  assign data_gnt    = timer_sel ? timer_req_ready : dbus_req_ready;
  assign data_rvalid = timer_pending ? timer_resp_valid : dbus_resp_valid;
  assign data_rdata  = timer_pending ? timer_resp_data : dbus_resp_data;

  always @(posedge clock) begin
    if (!resetN) timer_pending <= 1'b0;
    else if (data_req & data_gnt) timer_pending <= timer_sel;
    else if (data_rvalid) timer_pending <= 1'b0;
  end

  TemplateCore core (
    .clock(clock),
    .resetN(resetN),
    .instr_req(instr_req),
    .instr_gnt(instr_gnt),
    .instr_rvalid(instr_rvalid),
    .instr_addr(instr_addr),
    .instr_rdata(instr_rdata),
    .data_req(data_req),
    .data_gnt(data_gnt),
    .data_rvalid(data_rvalid),
    .data_we(data_we),
    .data_be(data_be),
    .data_addr(data_addr),
    .data_wdata(data_wdata),
    .data_rdata(data_rdata)
  );

endmodule
