// The subject: lowRISC Ibex behind the shared boundary. Its native valid/grant
// ports adapt to the two simulator-answered buses; everything else is the core
// as published.
module IbexSubject(
  input  wire clock,
  input  wire reset
);

  wire resetN = ~reset;

  wire        instr_req, instr_gnt, instr_rvalid;
  wire [31:0] instr_addr, instr_rdata;

  wire        data_req, data_gnt, data_rvalid, data_we;
  wire [3:0]  data_be;
  wire [31:0] data_addr, data_wdata, data_rdata;

  // Ibex resets to `{boot_addr_i[31:8], 8'h80}` while the platform's entry is
  // 0x8000_0000, so the first fetch of the reset vector is answered with
  // `j 0x8000_0000` (0xF81FF06F) instead of memory: a payload linked for the
  // platform runs unchanged. Only that first fetch is replaced — the address
  // itself still reads and executes from memory later on.
  localparam [31:0] EntryAddr = 32'h8000_0080;
  localparam [31:0] EntryJump = 32'hF81F_F06F;

  reg         boot_pending, boot_resp_valid;

  wire        dpi_req_ready, dpi_resp_valid;
  wire [31:0] dpi_resp_data;
  wire        boot_hit = boot_pending & instr_req & (instr_addr == EntryAddr);

  always @(posedge clock) begin
    if (!resetN) begin
      boot_pending <= 1'b1;
      boot_resp_valid <= 1'b0;
    end else begin
      boot_resp_valid <= boot_hit;
      if (boot_hit) boot_pending <= 1'b0;
    end
  end

  assign instr_gnt    = boot_hit ? 1'b1 : dpi_req_ready;
  assign instr_rvalid = boot_resp_valid | dpi_resp_valid;
  assign instr_rdata  = boot_resp_valid ? EntryJump : dpi_resp_data;

  IbusDpiDevice ibus (
    .clock(clock),
    .resetN(resetN),
    .bus_req_valid(instr_req & ~boot_hit),
    .bus_req_ready(dpi_req_ready),
    .bus_req_bits_addr(instr_addr),
    .bus_req_bits_user(4'd0),
    .bus_req_bits_id(1'b0),
    .bus_resp_valid(dpi_resp_valid),
    .bus_resp_ready(1'b1),
    .bus_resp_bits_data(dpi_resp_data),
    .bus_resp_bits_user(),
    .bus_resp_bits_id()
  );

  wire [31:0] timer_local = data_addr - 32'h0020_0000;
  wire        timer_sel = timer_local < 32'h0000_0020;
  wire [31:0] clint_local = data_addr - 32'h0200_0000;
  wire        clint_sel = clint_local < 32'h0000_c000;

  wire        timer_req_ready, timer_resp_valid;
  wire [31:0] timer_resp_data;
  wire        clint_req_ready, clint_resp_valid, clint_irq;
  wire [31:0] clint_resp_data;

  localparam [1:0] SrcDpi   = 2'd0;
  localparam [1:0] SrcTimer = 2'd1;
  localparam [1:0] SrcClint = 2'd2;
  reg [1:0] pending;

  wire        dbus_req_ready, dbus_resp_valid;
  wire [31:0] dbus_resp_data;

  BusDpiDevice dbus (
    .clock(clock),
    .resetN(resetN),
    .bus_req_valid(data_req & ~timer_sel & ~clint_sel),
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

  assign data_gnt    = timer_sel ? timer_req_ready : clint_sel ? clint_req_ready : dbus_req_ready;
  assign data_rvalid = pending == SrcTimer ? timer_resp_valid
                     : pending == SrcClint ? clint_resp_valid
                     : dbus_resp_valid;
  assign data_rdata  = pending == SrcTimer ? timer_resp_data
                     : pending == SrcClint ? clint_resp_data
                     : dbus_resp_data;

  always @(posedge clock) begin
    if (!resetN) pending <= SrcDpi;
    else if (data_req & data_gnt) pending <= timer_sel ? SrcTimer : clint_sel ? SrcClint : SrcDpi;
    else if (data_rvalid) pending <= SrcDpi;
  end

  // The platform's time base: the same counter core and tile carry, so a
  // program's second is the same on every object and a run repeats itself.
  Clint clint (
    .clock(clock),
    .resetN(resetN),
    .timeResetN(1'b1),
    .bus_req_valid(data_req & clint_sel),
    .bus_req_ready(clint_req_ready),
    .bus_req_bits_addr(data_addr),
    .bus_req_bits_wdata(data_wdata),
    .bus_req_bits_wen(data_we),
    .bus_req_bits_wstrb(data_be),
    .bus_req_bits_user(4'd0),
    .bus_req_bits_id(1'b0),
    .bus_resp_valid(clint_resp_valid),
    .bus_resp_ready(1'b1),
    .bus_resp_bits_data(clint_resp_data),
    .bus_resp_bits_user(),
    .bus_resp_bits_id(),
    .boundary_timer_interrupt(clint_irq)
  );

  ibex_top #(
    .BaseIsa(ibex_pkg::BaseIsaRV32I),
    .RV32M(ibex_pkg::RV32MFast),
    .RV32B(ibex_pkg::RV32BNone),
    .RegFile(ibex_pkg::RegFileFF),
    .ICache(1'b0),
    .BranchPredictor(1'b0),
    .SecureIbex(1'b0),
    .PMPEnable(1'b0),
    .MemECC(1'b0)
  ) core (
    .clk_i(clock),
    .rst_ni(resetN),
    .test_en_i(1'b0),
    .ram_cfg_icache_tag_i('{default: '0}),
    .ram_cfg_icache_tag_o(),
    .ram_cfg_icache_data_i('{default: '0}),
    .ram_cfg_icache_data_o(),
    .cheriot_enable_i(ibex_pkg::IbexMuBiOff),
    .hart_id_i(32'd0),
    .boot_addr_i(32'h8000_0000),
    .trvk_heap_base_addr_i(32'd0),
    .instr_req_o(instr_req),
    .instr_gnt_i(instr_gnt),
    .instr_rvalid_i(instr_rvalid),
    .instr_addr_o(instr_addr),
    .instr_rdata_i(instr_rdata),
    .instr_rdata_intg_i(7'd0),
    .instr_err_i(1'b0),
    .data_req_o(data_req),
    .data_gnt_i(data_gnt),
    .data_rvalid_i(data_rvalid),
    .data_we_o(data_we),
    .data_be_o(data_be),
    .data_addr_o(data_addr),
    .data_wdata_o(data_wdata),
    .data_wdata_intg_o(),
    .data_tag_o(),
    .data_rdata_i(data_rdata),
    .data_rdata_intg_i(7'd0),
    .data_tag_i(1'b0),
    .data_err_i(1'b0),
    .trvk_revbm_req_o(),
    .trvk_revbm_gnt_i(1'b0),
    .trvk_revbm_rvalid_i(1'b0),
    .trvk_revbm_addr_o(),
    .trvk_revbm_rdata_i(32'd0),
    .trvk_revbm_rdata_intg_i(7'd0),
    .trvk_revbm_err_i(1'b0),
    .irq_software_i(1'b0),
    .irq_timer_i(1'b0),
    .irq_external_i(1'b0),
    .irq_fast_i(15'd0),
    .irq_nm_i(1'b0),
    .scramble_key_valid_i(1'b0),
    .scramble_key_i('0),
    .scramble_nonce_i('0),
    .scramble_req_o(),
    .debug_req_i(1'b0),
    .crash_dump_o(),
    .double_fault_seen_o(),
    .fetch_enable_i(ibex_pkg::IbexMuBiOn),
    .mcounteren_writable_i(ibex_pkg::IbexMuBiOn),
    .alert_minor_o(),
    .alert_major_internal_o(),
    .alert_major_bus_o(),
    .core_sleep_o(),
    .scan_rst_ni(resetN),
    .lockstep_cmp_en_o(),
    .data_req_shadow_o(),
    .data_we_shadow_o(),
    .data_be_shadow_o(),
    .data_addr_shadow_o(),
    .data_wdata_shadow_o(),
    .data_wdata_intg_shadow_o(),
    .instr_req_shadow_o(),
    .instr_addr_shadow_o()
  );

endmodule
