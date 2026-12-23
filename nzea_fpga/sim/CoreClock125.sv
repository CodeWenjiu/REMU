`timescale 1ps/1ps

module CoreClock125 #(parameter integer MHz = 125, parameter bit Shared = 0);
  localparam integer TolerancePs = (1000000 % MHz == 0) ? 0 : MHz;
  reg clk50 = 0;
  reg resetN = 0;
  always #10000 clk50 = ~clk50;

  Top dut (.CLK_50M(clk50), .RESET(resetN), .UART_RX(1'b1));

  wire locked;
  if (Shared) assign locked = dut.clockingWizard.locked;
  else assign locked = dut.clockingWizard.locked && dut.corePll.locked;
  always @(posedge dut.tile.clock)
    if (dut.timeSync.syncN === 1'b1 && locked !== 1'b1)
      $fatal(1, "core clock domain released before clock lock");

  reg [1:0] releasePipe = 0;
  always @(posedge dut.tile.clock or negedge dut.timeSync.rawN)
    if (!dut.timeSync.rawN) releasePipe <= 0;
    else releasePipe <= {releasePipe[0], 1'b1};

  always @(negedge dut.tile.clock)
    if (resetN && dut.timeSync.syncN !== releasePipe[1]) $fatal(1, "expected two-edge reset release");

  integer cycles = 0;
  always @(posedge dut.tile.clock) begin
    if (dut.tile.clint.timeResetN !== 1'b1) cycles = 0;
    else begin
      if (dut.tile.clint.mtime !== (cycles * 10 / MHz)) $fatal(1, "wrong mtime at cycle %0d", cycles);
      cycles = cycles + 1;
    end
  end

  // At a 1200 MHz VCO the 1 ps XSim model quantizes both nominal 625 ps offsets to 624 ps.
  time startCore, startDdr, startPads, loadPhase, strobePhase;
  initial begin
    repeat (2) begin
      repeat (100) @(posedge clk50);
      if (dut.timeSync.syncN !== 1'b0 || dut.ddr3Sync.syncN !== 1'b0)
        $fatal(1, "reset did not assert");
      resetN = 1;
      wait (locked && dut.timeSync.syncN && dut.ddr3Sync.syncN);
      fork
        begin
          @(posedge dut.tile.clock);
          startCore = $time;
          repeat (MHz) @(posedge dut.tile.clock);
          // A non-integral period can round by up to 1 ps per cycle at this timescale.
          if ($time - startCore < 1000000 - TolerancePs || $time - startCore > 1000000 + TolerancePs)
            $fatal(1, "expected %0d MHz core, got %0d ps for %0d cycles", MHz, $time - startCore, MHz);
        end
        begin
          @(posedge dut.memory.clk200_0);
          startDdr = $time;
          @(posedge dut.memory.clk200_45);
          loadPhase = $time - startDdr;
          @(posedge dut.memory.clk200_180);
          if ($time - startDdr != 2500) $fatal(1, "DDR capture phase");
          @(posedge dut.memory.clk200_0);
          if ($time - startDdr != 5000) $fatal(1, "expected 200 MHz controller");
        end
        begin
          @(posedge dut.memory.clk400_0);
          startPads = $time;
          @(posedge dut.memory.clk400_90);
          strobePhase = $time - startPads;
          @(posedge dut.memory.clk400_0);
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
