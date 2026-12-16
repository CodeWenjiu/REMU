module fp_retire #(parameter WORDS = 0, EVENTS = 0);
    reg clock = 0, reset = 1;
    always #5 clock = !clock;
    NzeaTile dut(.clock(clock), .reset(reset), .timeReset(reset), .ram_clock(clock));
    integer cycle = 0, seen = 0, traps = 0, returns = 0, interrupts = 0;
    reg [63:0] expected [0:EVENTS-1];
    wire [14:0] meta = {dut.core.fp_trace_bits_write, dut.core.fp_trace_bits_dirty,
        dut.core.fp_trace_bits_write ? dut.core.fp_trace_bits_rd : 5'b0, dut.core.fp_trace_bits_fcsr};
    initial begin
        $readmemh("fp_retire.hex", dut.ram.mem.mem, 0, WORDS-1);
        $readmemh("expected.hex", expected);
        repeat (5) @(negedge clock);
        reset = 0;
    end
    always @(posedge clock) if (!reset) begin
        cycle++;
        if (cycle > 4000) $fatal(1, "timeout after %0d FP commits and %0d traps", seen, traps);
        if (dut.core.trap_report_valid) begin
            if (dut.core.trap_report_bits_is_mret) returns++;
            else if (dut.core.trap_report_bits_mcause == 32'h80000007) begin
                if (!dut.core.fp_trace_valid || !dut.core.fp_trace_bits_write || dut.core.fp_trace_bits_rd !== 25 ||
                    (dut.core.trap_report_bits_mstatus & 32'h80006000) !== 32'h80006000)
                    $fatal(1, "interrupt did not preserve retiring FP state");
                interrupts++;
            end else begin
                if (dut.core.trap_report_bits_mcause !== 2) $fatal(1, "unexpected trap");
                if (dut.core.commit_msg_valid || dut.core.fp_trace_valid) $fatal(1, "fault retired");
                traps++;
            end
        end
        if (dut.core.fp_trace_valid) begin
            if (!dut.core.commit_msg_valid || seen >= EVENTS || meta !== expected[seen][46:32] ||
                (expected[seen][47] && dut.core.fp_trace_bits_data !== expected[seen][31:0]))
                $fatal(1, "FP event %0d expected %h got %h %h", seen, expected[seen], meta, dut.core.fp_trace_bits_data);
            if (meta[14] && dut.core.commit_msg_bits_rd_index !== 0) $fatal(1, "FPR write aliases GPR");
            seen++;
        end
        if (dut.finisher.bus_req_valid && dut.finisher.bus_req_ready && dut.finisher.bus_req_bits_wen) begin
            if (seen != EVENTS || traps != 4 || interrupts != 1 || returns != traps + interrupts || dut.finisher.bus_req_bits_wdata !== 1)
                $fatal(1, "failed after %0d FP commits, %0d traps and %0d returns", seen, traps, returns);
            $display("FP PASS events=%0d traps=%0d irqs=%0d cycles=%0d", seen, traps, interrupts, cycle);
            $finish;
        end
    end
endmodule
