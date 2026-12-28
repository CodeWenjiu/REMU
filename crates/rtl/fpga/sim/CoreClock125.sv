`timescale 1ps/1ps

module CoreClock125 #(parameter integer MHz = 125, parameter bit Shared = 0);
  localparam integer TolerancePs = (1000000 % MHz == 0) ? 0 : MHz;
  reg clk50 = 0;
  reg resetN = 0;
  always #10000 clk50 = ~clk50;

  Top dut (.CLK_50M(clk50), .RESET(resetN), .UART_RX(1'b1));

  wire core_clock = dut.boardLogic.clk_core;
  wire time_sync_n = dut.boardLogic.timeSync.sync_n;
  wire time_raw_n = dut.boardLogic.timeSync.raw_n;
  wire ddr3_sync_n = dut.boardLogic.ddr3Sync.sync_n;
  wire clint_time_reset_n = dut.boardLogic.tile.clint.timeResetN;
  wire [63:0] clint_mtime = dut.boardLogic.tile.clint.mtime;
  wire clk200_0 = dut.dqsPads.clk200;
  wire clk200_45 = dut.dqPads.clk200Dqs;
  wire clk200_180 = dut.dqPads.clk200Inv;
  wire clk400_0 = dut.dqPads.clk400;
  wire clk400_90 = dut.dqPads.clk400Dqs;

  wire locked;
  if (Shared) assign locked = dut.clockingWizard.locked;
  else assign locked = dut.clockingWizard.locked && dut.corePll.locked;
  always @(posedge core_clock)
    if (time_sync_n === 1'b1 && locked !== 1'b1)
      $fatal(1, "core clock domain released before clock lock");

  reg [1:0] releasePipe = 0;
  always @(posedge core_clock or negedge time_raw_n)
    if (!time_raw_n) releasePipe <= 0;
    else releasePipe <= {releasePipe[0], 1'b1};

  always @(negedge core_clock)
    if (resetN && time_sync_n !== releasePipe[1]) $fatal(1, "expected two-edge reset release");

  integer cycles = 0;
  always @(posedge core_clock) begin
    if (clint_time_reset_n !== 1'b1) cycles = 0;
    else begin
      if (clint_mtime !== (cycles * 10 / MHz)) $fatal(1, "wrong mtime at cycle %0d", cycles);
      cycles = cycles + 1;
    end
  end

  // At a 1200 MHz VCO the 1 ps XSim model quantizes both nominal 625 ps offsets to 624 ps.
  time startCore, startDdr, startPads, loadPhase, strobePhase;
  initial begin
    repeat (2) begin
      repeat (100) @(posedge clk50);
      if (time_sync_n !== 1'b0 || ddr3_sync_n !== 1'b0)
        $fatal(1, "reset did not assert");
      resetN = 1;
      wait (locked && time_sync_n && ddr3_sync_n);
      fork
        begin
          @(posedge core_clock);
          startCore = $time;
          repeat (MHz) @(posedge core_clock);
          // A non-integral period can round by up to 1 ps per cycle at this timescale.
          if ($time - startCore < 1000000 - TolerancePs || $time - startCore > 1000000 + TolerancePs)
            $fatal(1, "expected %0d MHz core, got %0d ps for %0d cycles", MHz, $time - startCore, MHz);
        end
        begin
          @(posedge clk200_0);
          startDdr = $time;
          @(posedge clk200_45);
          loadPhase = $time - startDdr;
          @(posedge clk200_180);
          if ($time - startDdr != 2500) $fatal(1, "DDR capture phase");
          @(posedge clk200_0);
          if ($time - startDdr != 5000) $fatal(1, "expected 200 MHz controller");
        end
        begin
          @(posedge clk400_0);
          startPads = $time;
          @(posedge clk400_90);
          strobePhase = $time - startPads;
          @(posedge clk400_0);
          if ($time - startPads != 2500) $fatal(1, "expected 400 MHz pads");
        end
      join
      if (loadPhase != strobePhase || loadPhase < 624 || loadPhase > 626)
        $fatal(1, "DDR phase mismatch: load=%0d ps strobe=%0d ps", loadPhase, strobePhase);
      if (cycles < MHz) $fatal(1, "CLINT never started");
      @(negedge clk50);
      resetN = 0;
    end
    $display("CoreClock%0d: PASS — %0d MHz core, DDR frequencies and phases, reset and relock", MHz, MHz);
    $finish;
  end

  initial #1ms $fatal(1, "clock lock timeout");
endmodule
