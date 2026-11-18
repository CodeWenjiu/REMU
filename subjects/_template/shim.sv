// The shared part of every subject: the boundary, the timer, and the window
// decode. Replace `TemplateCore` and the adapter around it; keep the port list
// and the timer instance.
//
// Port widths follow the compiler's: userWidth = 4 and idWidth = 1 here. Take
// them from `nzea_rtl`'s LiteBus if the object needs another shape.
module TemplateSubject(
  input  wire        clock,
  input  wire        resetN,

  // ibus: LiteBusRO
  output wire        ibus_req_valid,
  input  wire        ibus_req_ready,
  output wire [31:0] ibus_req_bits_addr,
  output wire [3:0]  ibus_req_bits_user,
  output wire        ibus_req_bits_id,
  input  wire        ibus_resp_valid,
  output wire        ibus_resp_ready,
  input  wire [31:0] ibus_resp_bits_data,
  input  wire [3:0]  ibus_resp_bits_user,
  input  wire        ibus_resp_bits_id,

  // dbus: LiteBusRW
  output wire        dbus_req_valid,
  input  wire        dbus_req_ready,
  output wire [31:0] dbus_req_bits_addr,
  output wire [31:0] dbus_req_bits_wdata,
  output wire        dbus_req_bits_wen,
  output wire [3:0]  dbus_req_bits_wstrb,
  output wire [3:0]  dbus_req_bits_user,
  output wire        dbus_req_bits_id,
  input  wire        dbus_resp_valid,
  output wire        dbus_resp_ready,
  input  wire [31:0] dbus_resp_bits_data,
  input  wire [3:0]  dbus_resp_bits_user,
  input  wire        dbus_resp_bits_id
);

  // The object: its native fetch and data ports adapt to the bus above.
  TemplateCore core (
    .clock  (clock),
    .resetN (resetN)
  );

  // The timer: window 0x0020_0000, 32 bytes.
  wire        timer_req_ready;
  wire        timer_resp_valid;
  wire [31:0] timer_resp_data;
  wire [3:0]  timer_resp_user;
  wire        timer_resp_id;
  wire        timer_sel = dbus_req_bits_addr[31:5] == 27'h100000;

  BenchTimer timer (
    .clock              (clock),
    .resetN             (resetN),
    .bus_req_valid      (dbus_req_valid & timer_sel),
    .bus_req_ready      (timer_req_ready),
    .bus_req_bits_addr  (dbus_req_bits_addr),
    .bus_req_bits_wdata (dbus_req_bits_wdata),
    .bus_req_bits_wen   (dbus_req_bits_wen),
    .bus_req_bits_wstrb (dbus_req_bits_wstrb),
    .bus_req_bits_user  (dbus_req_bits_user),
    .bus_req_bits_id    (dbus_req_bits_id),
    .bus_resp_valid     (timer_resp_valid),
    .bus_resp_ready     (dbus_resp_ready),
    .bus_resp_bits_data (timer_resp_data),
    .bus_resp_bits_user (timer_resp_user),
    .bus_resp_bits_id   (timer_resp_id)
  );
endmodule
