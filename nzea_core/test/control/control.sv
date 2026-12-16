module control;
    bit clock, resetN;
    always #5 clock = !clock;
    logic [31:0] mem [0:16383];
    logic [31:0] iData, dData;
    logic [101:0] iUser;
    logic [5:0] dUser;
    logic iValid, dValid, iId, dId;
    wire iReady = !iValid || dut.ibus_resp_ready;
    wire dReady = !dValid || dut.dbus_resp_ready;
    Core dut(.clock(clock), .resetN(resetN), .irq(0),
        .ibus_req_ready(iReady), .ibus_resp_valid(iValid), .ibus_resp_bits_data(iData),
        .ibus_resp_bits_user(iUser), .ibus_resp_bits_id(iId),
        .dbus_req_ready(dReady), .dbus_resp_valid(dValid), .dbus_resp_bits_data(dData),
        .dbus_resp_bits_user(dUser), .dbus_resp_bits_id(dId));
    integer cycle = 0, commits = 0, start = -1, steps = 0, low = 65536, trace, issue, results;
    wire [31:0] addr = dut.dbus_req_bits_addr;
    wire [31:0] data = dut.dbus_req_bits_wdata;
    wire [31:0] pc = dut.back.isex_pc;
`ifdef BASELINE
    wire miss = dut.back.int_0.path_result_mispredict;
`else
    wire miss = dut.back.int_0.redirect_valid;
`endif
    initial begin
        $readmemh("step.hex", mem);
        trace = $fopen("commit.txt", "w");
        issue = $fopen("execute.txt", "w");
        results = $fopen("outputs.txt", "w");
        repeat (5) @(negedge clock);
        resetN = 1;
    end
    always @(posedge clock) if (resetN) begin
        cycle++;
        if (cycle > 250000 || dut.trap_report_valid) $fatal(1, "timeout or trap at %h", pc);
        if (dut.back.isexValid && dut.back.view_first)
            $fdisplay(issue, "%0d %08h %b %08h", cycle, pc, miss, mem[pc[15:2]]);
        if (dut.commit_msg_valid) begin
            commits++;
            $fdisplay(trace, "%08h %02h %08h %b %b %03h %08h", dut.commit_msg_bits_next_pc,
                dut.commit_msg_bits_rd_index, dut.commit_msg_bits_rd_index == 0 ? 0 : dut.commit_msg_bits_rd_value,
                dut.commit_msg_bits_is_mmio, dut.commit_msg_bits_csr_valid,
                dut.commit_msg_bits_csr_valid ? dut.commit_msg_bits_csr_addr : 12'b0,
                dut.commit_msg_bits_csr_valid ? dut.commit_msg_bits_csr_data : 0);
        end
        if (iReady) begin
            iValid <= dut.ibus_req_valid;
            iData <= mem[dut.ibus_req_bits_addr[15:2]];
            iUser <= dut.ibus_req_bits_user;
            iId <= dut.ibus_req_bits_id;
        end
        if (dReady) begin
            dValid <= dut.dbus_req_valid;
            dData <= mem[addr[15:2]];
            dUser <= dut.dbus_req_bits_user;
            dId <= dut.dbus_req_bits_id;
        end
        if (dReady && dut.dbus_req_valid) begin
            if (addr[31:16] == 16'h8000) begin
                if (dut.dbus_req_bits_wen) begin
                    if (addr == 32'h8000c000) $fdisplay(results, "%08h", data);
                    else begin
                        if (addr[15:0] > 16'hc000 && {16'b0,addr[15:0]} < low) low = {16'b0,addr[15:0]};
                        for (int i = 0; i < 4; ++i) if (dut.dbus_req_bits_wstrb[i])
                            mem[addr[15:2]][i*8+:8] <= data[i*8+:8];
                    end
                end
            end else if (!dut.dbus_req_bits_wen || data != 1) $fatal(1, "bad MMIO access %h", addr);
            else case (addr)
                'h200000: begin
                    if (start >= 0) $fatal(1, "duplicate start");
                    start = cycle;
                end
                'h200004: begin
                    if (start < 0) $fatal(1, "unexpected stop");
                    $display("step %0d %0d %0d %0d", steps, start, cycle, cycle-start);
                    steps++;
                    start = -1;
                end
                'h100000: begin
                    if (steps != 8 || start >= 0) $fatal(1, "missing steps");
                    $display("done cycles=%0d commits=%0d stack_bytes=%0d", cycle, commits, 65536-low);
                    $finish;
                end
                default: $fatal(1, "bad address %h", addr);
            endcase
        end
    end
endmodule
