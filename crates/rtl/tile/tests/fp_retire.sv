module fp_retire #(parameter WORDS = 0, EVENTS = 0);
    reg clock = 0, reset = 1;
    always #5 clock = !clock;
    NzeaTile dut(.clock(clock), .reset(reset), .time_reset(reset), .ram_clock(clock));
    integer cycle = 0, seen = 0, traps = 0, returns = 0, interrupts = 0;
    initial if ($test$plusargs("irq_at_fdiv")) begin
        // MTIP is already pending at CSRW mstatus. Delay its delivery until the FPR write edge.
        force dut.core.irq = 32'b0;
        do @(negedge clock); while (!(dut.core.fp_trace_valid === 1'b1 &&
            dut.core.fp_trace_bits_write === 1'b1 && dut.core.fp_trace_bits_rd === 5'd25));
        if (dut.clint_timer_interrupt !== 1'b1) $fatal(1, "expected pending MTIP before FDIV");
        release dut.core.irq;
    end
    reg [63:0] expected [0:EVENTS-1];
    wire [14:0] meta = {dut.core.fp_trace_bits_write, dut.core.fp_trace_bits_dirty,
        dut.core.fp_trace_bits_write ? dut.core.fp_trace_bits_rd : 5'b0, dut.core.fp_trace_bits_fcsr};
    initial begin
        $readmemh("fp_retire.hex", dut.ram.mem.mem_ext.Memory, 0, WORDS-1);
        $readmemh("expected.hex", expected);
        repeat (5) @(negedge clock);
        reset = 0;
    end
    always @(posedge clock) if (!reset) begin
        cycle++;
        if ($test$plusargs("trace") && dut.core.commit_msg_valid)
            $display("cycle=%d next=%h rd=%d data=%h csr=%h csr_data=%h", cycle,
                     dut.core.commit_msg_bits_next_pc, dut.core.commit_msg_bits_rd_index,
                     dut.core.commit_msg_bits_rd_value, dut.core.commit_msg_bits_csr_addr,
                     dut.core.commit_msg_bits_csr_data);
        if (cycle > 4000) $fatal(1, "timeout after %0d FP commits and %0d traps", seen, traps);
        if (dut.core.trap_report_valid) begin
            if (dut.core.trap_report_bits_is_mret) returns++;
            else if (dut.core.trap_report_bits_mcause == 32'h80000007) begin
                if ($test$plusargs("irq_at_fdiv")) begin
                    if (dut.core.fp_trace_valid !== 1'b1 || dut.core.fp_trace_bits_write !== 1'b1 ||
                        dut.core.fp_trace_bits_rd !== 25 ||
                        (dut.core.trap_report_bits_mstatus & 32'h80006000) !== 32'h80006000)
                        $fatal(1, "interrupt did not preserve retiring FP state");
                end else if (dut.core.fp_trace_valid !== 1'b0 || dut.core.commit_msg_valid !== 1'b1 ||
                             dut.core.commit_msg_bits_csr_valid !== 1'b1 || dut.core.commit_msg_bits_csr_addr !== 12'h300 ||
                             dut.core.commit_msg_bits_csr_data !== 32'h2008 ||
                             dut.core.trap_report_bits_mstatus !== 32'h3880)
                    $fatal(1, "pending MTIP did not preempt FDIV at CSRW mstatus");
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
