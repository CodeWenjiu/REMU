module control;
    bit clock, reset_n;
    always #5 clock = !clock;
    logic [31:0] mem [0:16383];
    logic [31:0] iData, dData;
    logic [3:0] iUser;
    logic [5:0] dUser;
    logic iValid, dValid, iId, dId;
    wire iReady = !iValid || dut.ibus_resp_ready;
    wire dReady = !dValid || dut.dbus_resp_ready;
    Core dut(.clock(clock), .reset_n(reset_n), .irq(0),
        .ibus_req_ready(iReady), .ibus_resp_valid(iValid), .ibus_resp_bits_data(iData),
        .ibus_resp_bits_user(iUser), .ibus_resp_bits_id(iId),
        .dbus_req_ready(dReady), .dbus_resp_valid(dValid), .dbus_resp_bits_data(dData),
        .dbus_resp_bits_user(dUser), .dbus_resp_bits_id(dId));
    integer cycle = 0, commits = 0, start = -1, steps = 0, low = 65536, trace, issue, results;
    integer corrections = 0;
    wire [31:0] addr = dut.dbus_req_bits_addr;
    wire [31:0] data = dut.dbus_req_bits_wdata;
    wire [31:0] pc = dut.back.isex_pc;
    wire issued = dut.back.isexValid && dut.back.slotFirst && !dut.back.flush_valid;
`ifdef COMPRESSED
    function automatic logic [31:0] instruction_at(input logic [31:0] address);
        logic [13:0] index;
        logic [31:0] raw;
        index = address[15:2];
        raw = address[1] ? {mem[index + 14'd1][15:0], mem[index][31:16]} : mem[index];
        return raw[1:0] == 2'b11 ? raw : {16'b0, raw[15:0]};
    endfunction
    wire [31:0] instruction = instruction_at(pc);
    wire [31:0] fetch_pc = dut.front.ifu.out_bits_pc;
    wire [31:0] fetched_inst = instruction_at(fetch_pc);
    wire is_rvc = fetched_inst[1:0] != 2'b11;
    wire [31:0] fetch_step = is_rvc ? 32'd2 : 32'd4;
    always @(posedge clock) if (reset_n && dut.front.ifu.out_valid && dut.front.ifu.out_ready) begin
        if (fetch_pc[0] || is_rvc !== dut.front.ifu.out_bits_is_rvc)
            $fatal(1, "wrong instruction boundary at %h", fetch_pc);
        if (!is_rvc && fetched_inst !== dut.front.ifu.out_bits_inst)
            $fatal(1, "wrong instruction word at %h", fetch_pc);
    end
`else
    wire [31:0] instruction = mem[pc[15:2]];
    wire [31:0] fetch_step = 32'd4;
`endif
`ifdef BASELINE
    wire miss = dut.back.int_0.path_result_mispredict;
`else
    wire miss = dut.back.int_0.redirect_valid;
`endif
`ifdef CHECK_HISTORY
    localparam E = $bits(dut.front.ifu.bpu.evidence);
    typedef struct packed {
        logic [31:0] pc, next_pc, inst;
        logic [E-1:0] evidence;
        logic prediction;
`ifdef COMPRESSED
        logic [1:0] count;
`endif
`ifdef CHECK_STAGED
        logic base, late;
`endif
    } sample_t;
    sample_t decoded[$], sample, expected;
`ifdef COMPRESSED
    bit stalled;
    logic [31:0] lookup_pc;
`else
    sample_t fetched[$];
`endif
    bit pending;
    integer trained = 0;
`ifdef CHECK_STAGED
    localparam G = $bits(dut.front.ifu.bpu.speculative_history);
    bit arriving;
    integer overrides = 0, helped = 0, hurt = 0;
    logic [31:0] insn, destination;
    sample_t result;
    final $display("branch corrections=%0d helped=%0d hurt=%0d", overrides, helped, hurt);
`endif
`ifdef CHECK_SPEC
    localparam H = $bits(dut.front.ifu.bpu.speculative_history);
    bit [H-1:0] resolved, history;
    function automatic bit [H-1:0] append_history(input bit [H-1:0] past, input bit taken);
        return (past << 1) | H'(taken);
    endfunction
`ifdef CHECK_STAGED
    bit [H-1:0] previous;
`endif
`endif
    always @(posedge clock) if (reset_n) begin
        if (pending !== dut.front.ifu.bpu.update_valid) $fatal(1, "missing or spurious resolution");
        if (pending) begin
            if (expected.pc !== dut.front.ifu.bpu.update_bits_pc || expected.evidence !== dut.front.ifu.bpu.training)
                $fatal(1, "wrong training snapshot for %h", expected.pc);
`ifdef COMPRESSED
            if (expected.count !== dut.front.ifu.bpu.update_bits_pht_count)
                $fatal(1, "wrong training counter for %h", expected.pc);
`endif
            if (dut.front.ifu.bpu.update_bits_conditional !== (expected.inst[6:0] == 7'h63))
                $fatal(1, "wrong branch kind for %h", expected.pc);
            if (dut.front.ifu.bpu.update_bits_conditional) trained++;
        end
        pending = 0;
        if (issued) begin
            if (decoded.size() == 0) $fatal(1, "issue without fetch at %h", pc);
            expected = decoded.pop_front();
            if (expected.pc !== pc) $fatal(1, "unexpected issue %h", pc);
            pending = expected.inst[6:0] inside {7'h63, 7'h67, 7'h6f};
`ifdef CHECK_STAGED
            if (pending && expected.inst[6:0] == 7'h63 && expected.prediction != expected.late) begin
                if (miss) hurt++;
                else helped++;
            end
`endif
        end
        if (dut.front.flush_valid) decoded.delete();
`ifdef COMPRESSED
        if (dut.front.flush_valid) stalled = 0;
        else begin
            if (stalled) begin
                if (!dut.front.ifu.out_valid || sample.pc !== fetch_pc ||
                    sample.next_pc !== dut.front.ifu.out_bits_next_pc || sample.inst !== dut.front.ifu.out_bits_inst)
                    $fatal(1, "stalled instruction changed at %h", sample.pc);
            end else if (dut.front.ifu.out_valid) begin
                if (lookup_pc !== fetch_pc) $fatal(1, "wrong predictor lookup %h for %h", lookup_pc, fetch_pc);
                sample.pc = fetch_pc;
                sample.inst = dut.front.ifu.out_bits_inst;
                sample.next_pc = dut.front.ifu.out_bits_next_pc;
                sample.prediction = sample.next_pc != fetch_pc + fetch_step;
                sample.evidence = dut.front.ifu.bpu.evidence;
                sample.count = dut.front.ifu.bpu.pred_count;
            end
            if (dut.front.ifu.out_valid && sample.count !== dut.front.ifu.out_bits_pht_count)
                $fatal(1, "wrong fetch counter for %h", sample.pc);
            stalled = dut.front.ifu.out_valid && !dut.front.ifu.out_ready;
            if (dut.front.ifu.out_valid && dut.front.ifu.out_ready) decoded.push_back(sample);
        end
        lookup_pc = dut.front.ifu.bpu.lookup_pc;
`else
`ifdef CHECK_STAGED
        if (arriving) begin
            result = fetched.pop_back();
            result.evidence = dut.front.ifu.bpu.evidence;
            result.late = result.base;
            for (int i = G; i < E; i += 2)
                if (result.evidence[i]) result.late = result.evidence[i+1];
            if (result.late !== dut.front.ifu.bpu.late_taken) $fatal(1, "provider mismatch %h", result.pc);
            fetched.push_back(result);
        end
        arriving = 0;
`endif
        if (dut.front.ifu.out_valid && dut.front.ifu.out_ready) begin
            sample = fetched.pop_front();
            if (sample.pc !== dut.front.ifu.out_bits_pc) $fatal(1, "unexpected response %h", sample.pc);
            sample.inst = mem[sample.pc[15:2]];
`ifdef CHECK_STAGED
            insn = sample.inst;
            if (insn[6:0] == 7'h63) begin
                destination = sample.pc + (sample.late ? {{20{insn[31]}},insn[7],insn[30:25],insn[11:8],1'b0} : 32'd4);
                if (destination !== dut.front.ifu.out_bits_next_pc) $fatal(1, "late target mismatch at %h", sample.pc);
                sample.late = destination != sample.pc + 4;
                if (sample.late != sample.prediction) overrides++;
            end
`endif
            decoded.push_back(sample);
        end
`ifndef CHECK_REGISTERED
        if (dut.front.flush_valid || (dut.front.ifu.out_valid && dut.front.ifu.out_ready &&
            dut.front.ifu.out_bits_next_pc != sample.next_pc)) fetched.delete();
`else
        if (dut.front.flush_valid || dut.front.ifu.predecodeRedirect) fetched.delete();
`endif
        else if (dut.front.ifu.ibus_req_valid && dut.front.ifu.ibus_req_ready) begin
            sample.pc = dut.front.ifu.ibus_req_bits_addr;
            sample.next_pc = dut.front.ifu.bpu.pred_next_pc;
            sample.prediction = sample.next_pc != sample.pc + 32'd4;
`ifdef CHECK_STAGED
            sample.base = dut.front.ifu.bpu.pred_count[1];
            arriving = 1;
`else
            sample.evidence = dut.front.ifu.bpu.evidence;
`endif
            fetched.push_back(sample);
        end
`endif
`ifdef CHECK_SPEC
`ifdef CHECK_STAGED
        if (previous !== dut.front.ifu.bpu.evidence[H-1:0]) $fatal(1, "wrong staged history at cycle %0d", cycle);
        previous = history;
`else
        if (history !== dut.front.ifu.bpu.evidence[H-1:0]) $fatal(1, "wrong history at cycle %0d", cycle);
`endif
        if (pending && expected.inst[6:0] == 7'h63)
            resolved = append_history(resolved, dut.back.int_0.bru.taken);
        history = resolved;
        foreach (decoded[i]) if (decoded[i].inst[6:0] == 7'h63)
`ifdef CHECK_STAGED
            history = append_history(history, decoded[i].late);
`else
            history = append_history(history, decoded[i].prediction);
`endif
`endif
    end
    final $display("conditional training=%0d", trained);
`endif
    initial begin
        $readmemh("step.hex", mem);
        trace = $fopen("commit.txt", "w");
        issue = $fopen("execute.txt", "w");
        results = $fopen("outputs.txt", "w");
        repeat (5) @(negedge clock);
        reset_n = 1;
    end
    always @(posedge clock) if (reset_n) begin
        cycle++;
`ifndef BASELINE
        if (dut.front.ifu.out_valid && dut.front.ifu.out_ready &&
            dut.front.ifu.out_bits_next_pc != (dut.front.ifu.out_bits_pc + fetch_step)) corrections++;
`endif
        if (cycle > 250000 || dut.trap_report_valid) $fatal(1, "timeout or trap at %h", pc);
        if (issued)
            $fdisplay(issue, "%0d %08h %b %08h", cycle, pc, miss, instruction);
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
                    $display("fetch corrections=%0d", corrections);
                    $display("done cycles=%0d commits=%0d stack_bytes=%0d", cycle, commits, 65536-low);
                    $finish;
                end
                default: $fatal(1, "bad address %h", addr);
            endcase
        end
    end
endmodule
