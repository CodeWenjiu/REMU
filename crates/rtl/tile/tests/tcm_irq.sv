`define RAM_MEM dut.ram.mem.mem_ext.Memory

module tcm_irq #(parameter WORDS = 0);
    reg clock = 0, reset = 1, previous = 0;
    always #5 clock = !clock;
    wire irq;
    NzeaTile dut(.clock(clock), .reset(reset), .time_reset(reset), .ram_clock(clock), .clint_timer_interrupt(irq));

    wire trap_report_valid = dut.core.trap_report_valid;
    wire [31:0] trap_report_mepc = dut.core.trap_report_bits_mepc;
    wire [31:0] trap_report_mcause = dut.core.trap_report_bits_mcause;
    wire trap_report_is_mret = dut.core.trap_report_bits_is_mret;
    wire commit_msg_valid = dut.core.commit_msg_valid;
    wire [31:0] commit_msg_next_pc = dut.core.commit_msg_bits_next_pc;
    wire [4:0] commit_msg_rd_index = dut.core.commit_msg_bits_rd_index;
    wire [31:0] commit_msg_rd_value = dut.core.commit_msg_bits_rd_value;
    integer mode, cycle = 0, events = 0, conflicts = 0;
    integer asserted = -1, trap = -1, first = -1, returned = -1;
    reg [31:0] epc, handler;

    initial begin
        if (!$value$plusargs("mode=%d", mode)) $fatal(1, "missing mode");
        handler = mode ? 'h20000000 : 'h80002000;
        $readmemh("tcm_irq.hex", `RAM_MEM, 0, WORDS-1);
        `RAM_MEM[1024] = mode;
        repeat (5) @(negedge clock);
        reset = 0;
    end
    always @(posedge clock) if (!reset) begin
        cycle = cycle + 1;
        if (cycle > 18000) $fatal(1, "IRQ timeout mode=%0d events=%0d", mode, events);
        if (dut.xbar.ins_0_req_valid && dut.xbar.ins_1_req_valid &&
            dut.xbar.ins_0_req_bits_addr[31:15] == 17'h4000 && dut.xbar.ins_1_req_bits_addr[31:15] == 17'h4000)
            conflicts++;

        if (irq && !previous) begin
            if (asserted >= 0) $fatal(1, "overlapping interrupts");
            asserted = cycle;
        end
        previous = irq;
        if (trap_report_valid) begin
            if (!commit_msg_valid || trap_report_mcause !== 32'h80000007)
                $fatal(1, "bad MTIP retirement");
            if (!trap_report_is_mret) begin
                if (!irq || asserted < 0 || trap >= 0 || commit_msg_next_pc !== handler)
                    $fatal(1, "bad trap entry");
                trap = cycle;
                epc = trap_report_mepc;
            end else begin
                if (irq || first < 0 || returned >= 0 || commit_msg_next_pc !== epc)
                    $fatal(1, "bad MRET");
                returned = cycle;
            end
        end else if (commit_msg_valid) begin
            if (trap >= 0 && first < 0) begin
                if (commit_msg_next_pc !== handler + 4 || commit_msg_rd_index !== 24 ||
                    commit_msg_rd_value !== events + 1) $fatal(1, "bad first handler commit");
                first = cycle;
            end else if (returned >= 0) begin
                $display("IRQ event=%0d trap=%0d handler=%0d mret=%0d resume=%0d", events, trap-asserted,
                    first-asserted, returned-asserted, cycle-returned);
                events++;
                asserted = -1;
                trap = -1;
                first = -1;
                returned = -1;
            end
        end
        if (dut.finisher.bus_req_valid && dut.finisher.bus_req_ready && dut.finisher.bus_req_bits_wen) begin
            if (events != 8 || asserted >= 0 || dut.finisher.bus_req_bits_wdata !== 1) $fatal(1, "IRQ count");
            $display("IRQ PASS mode=%0d conflicts=%0d", mode, conflicts);
            $finish;
        end
    end
endmodule
