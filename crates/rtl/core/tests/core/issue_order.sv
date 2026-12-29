module tb #(
    parameter XLEN = 32, IU = 1, DU = 1, HAS_M = 0, WORDS = 1, QUEUED = 0, RAS_DEPTH = 0, EXECUTE = 0, EARLY_JAL = 0
);
    reg clock = 0, reset_n = 0;
    always #5 clock = ~clock;
    integer cycle = 0;
    integer stalls = 0;
    integer transactions = 0;
    reg [31:0] code [0:127];
    reg memory_test, late_ack, branch_test, irq_test, fence_test;
    reg calls_test, hints_test;
    integer x5_issues = 0;
    reg load_retired = 0;
    integer lui_cycle = -1, addi_cycle = -1;
    integer links = 0;
    integer return_misses = 0, return_gaps = 0, return_cycle = -1, hints = 0;
    wire [XLEN-1:0] execute_pc = dut.back.int_0.path_issue_bits_pc;
    integer redirects = 0;
    reg early = 0, div_retired = 0;
    reg [31:0] irq = 0;
    reg [DU-1:0] store_tag;
    integer traps = 0;
    wire returning;
    wire [XLEN-1:0] epc;
    wire i_valid, i_ready, i_take;
    wire [XLEN-1:0] i_addr;
    wire [IU-1:0] i_user;
    reg i_reply = 0;
    reg [IU-1:0] i_tag;
    reg [XLEN-1:0] i_data;
    wire d_valid, d_ready, d_write, d_take;
    wire [XLEN-1:0] d_addr, d_value;
    wire [XLEN/8-1:0] d_mask;
    wire [DU-1:0] d_user;
    reg [DU-1:0] d_tag;
    integer delay = 0;
    wire commit, trap, mmio, csr;
    wire [XLEN-1:0] next_pc, value;
    wire [4:0] rd;

    integer stores = 0, acks = 0, release_cycle = 0;
    wire send_ack = fence_test ? (stores >= 32 && cycle >= release_cycle) :
                    memory_test && acks == 63 ? (late_ack ? (transactions >= 65 && delay <= 9) :
                                                 (stores == 65 && cycle >= release_cycle)) : 1'b1;
    wire ack = stores > acks && send_ack && delay != 1;
    integer mul_cycle = -1, div_cycle = -1;
    reg add_overlap = 0, div_overlap = 0;
    generate if (HAS_M && QUEUED) begin
        always @(posedge clock) if (reset_n && !memory_test) begin
            if (dut.back.int_0.long_accepted && dut.back.int_0.path_issue_bits_rd_index == 7)
                mul_cycle <= cycle;
            if (dut.back.int_0.path_done && dut.back.int_0.path_issue_bits_rd_index == 8)
                add_overlap <= mul_cycle >= 0 && cycle - mul_cycle < 3;
            if (dut.back.int_0.long_accepted && dut.back.int_0.path_issue_bits_rd_index == 12)
                div_cycle <= cycle;
            if (dut.back.int_0.path_done && dut.back.int_0.path_issue_bits_rd_index == 13)
                div_overlap <= div_cycle >= 0 && cycle - div_cycle < XLEN;
        end
        initial if ($test$plusargs("reset")) begin
            do @(negedge clock); while (dut.back.int_0.long_accepted !== 1);
            reset_n = 0;
            @(negedge clock);
            if (dut.back.completion.view_entries_0_valid !== 0 || dut.back.completion.view_entries_1_valid !== 0 ||
                dut.back.completion.view_entries_2_valid !== 0 || dut.back.completion.view_entries_3_valid !== 0)
                $fatal(1, "live queue entry after single-cycle reset");
            reset_n = 1;
        end
    end endgenerate
    Core dut (
        .clock(clock), .reset_n(reset_n), .irq(irq),
        .trap_report_bits_is_mret(returning), .trap_report_bits_mepc(epc),
        .ibus_req_valid(i_valid), .ibus_req_ready(i_ready),
        .ibus_req_bits_addr(i_addr), .ibus_req_bits_user(i_user),
        .ibus_resp_valid(i_reply), .ibus_resp_ready(i_take),
        .ibus_resp_bits_data(i_data), .ibus_resp_bits_user(i_tag), .ibus_resp_bits_id(1'b0),
        .dbus_req_valid(d_valid), .dbus_req_ready(d_ready),
        .dbus_req_bits_addr(d_addr), .dbus_req_bits_user(d_user),
        .dbus_req_bits_wen(d_write), .dbus_req_bits_wdata(d_value), .dbus_req_bits_wstrb(d_mask),
        .dbus_resp_valid(delay == 1 || ack), .dbus_resp_ready(d_take),
        .dbus_resp_bits_data(ack ? XLEN'(99) : XLEN'(17)),
        .dbus_resp_bits_user(ack ? store_tag : d_tag), .dbus_resp_bits_id(1'b0),
        .commit_msg_valid(commit), .commit_msg_bits_next_pc(next_pc),
        .commit_msg_bits_rd_index(rd), .commit_msg_bits_rd_value(value),
        .commit_msg_bits_is_mmio(mmio), .commit_msg_bits_csr_valid(csr), .trap_report_valid(trap)
    );

    generate if (RAS_DEPTH > 0) begin
        wire stack_valid = dut.front.ifu.bpu.ras.valid;
        reg check_clear = 0;
        always @(posedge clock) if (reset_n) begin
            if (irq_test && trap && !returning && stack_valid !== 1) $fatal(1, "IRQ did not interrupt a live stack");
            if (check_clear && stack_valid !== 0) $fatal(1, "stack survived a retirement redirect");
            check_clear <= trap;
            if (hints_test && dut.back.bp_update_valid) begin
                case (dut.back.bp_update_bits_pc[7:0])
                    4, 32: if ({dut.back.bp_update_bits_ras_pop, dut.back.bp_update_bits_ras_push} !== 2'b01)
                        $fatal(1, "expected push");
                    16: if ({dut.back.bp_update_bits_ras_pop, dut.back.bp_update_bits_ras_push} !== 2'b11)
                        $fatal(1, "expected coroutine pop/push");
                    8, 40: if ({dut.back.bp_update_bits_ras_pop, dut.back.bp_update_bits_ras_push} !== 2'b10)
                        $fatal(1, "expected pop");
                    default: if ({dut.back.bp_update_bits_ras_pop, dut.back.bp_update_bits_ras_push} !== 2'b00)
                        $fatal(1, "unexpected stack action");
                endcase
                if (dut.back.bp_update_bits_pc[7:0] != 52) hints <= hints + 1;
            end
        end
    end endgenerate

    assign i_ready = (!i_reply || i_take) && (irq_test || calls_test || cycle % 7 != 3);
    assign d_ready = memory_test || fence_test || (stalls == 3 && delay == 0);
    localparam [XLEN-1:0] RESULT = HAS_M ? 64 : 33;
    always @(posedge clock) if (reset_n) begin
        cycle <= cycle + 1;
        if (cycle > 512) $fatal(1, "timeout: %0d data requests", transactions);
        if (memory_test && !late_ack && delay == 6) irq <= 128;
        if (commit && rd == 4) load_retired <= 1;
        if (dut.middle.moved_valid && dut.middle.moved_ready) begin
            if (dut.middle.moved_bits_rd_index == 5 && !load_retired && !(commit && rd == 4))
                x5_issues <= x5_issues + 1;
            if (dut.middle.moved_bits_rd_index == 18) begin
                if (lui_cycle < 0) lui_cycle <= cycle;
                else addi_cycle <= cycle;
            end
        end
        if ((calls_test || hints_test) && d_valid) $fatal(1, "unexpected data request");
        if (calls_test && dut.back.int_0.path_issue_first && dut.back.int_0.path_issue_valid) begin
            if (return_cycle >= 0) begin
                if (cycle - return_cycle - 1 > 4)
                    $fatal(1, "return recovery took %0d idle cycles on an unstalled bus", cycle - return_cycle - 1);
                return_gaps <= return_gaps + cycle - return_cycle - 1;
                return_cycle <= -1;
            end
            if (dut.back.redirect_valid && (execute_pc == 32'h80000038 || execute_pc == 32'h80000054)) begin
                return_misses <= return_misses + 1;
                return_cycle <= cycle;
            end
        end
        if (branch_test) begin
            if (d_valid) $fatal(1, "wrong-path data request");
            if (commit && rd == 6) div_retired <= 1;
            if (dut.front.flush_valid && dut.front.flush_next_pc != 32'h80000040) redirects <= redirects + 1;
            if (dut.front.flush_valid && dut.front.flush_next_pc == 32'h80000020 && !div_retired && !(commit && rd == 6))
                early <= 1;
        end
        if (irq_test) begin
            if (d_valid) $fatal(1, "wrong-path data request during interrupt");
            if (irq != 0 && (!trap || !dut.front.flush_valid || dut.front.flush_next_pc !== 32'h8000002c ||
                             dut.back.redirect_valid !== 0 || rd !== 7))
                $fatal(1, "IRQ lost to younger branch: trap=%b next=%h rd=%d", trap, dut.front.flush_next_pc, rd);
            if (commit && rd == 1) begin
                if (traps != 2 || value !== 32'h80000028) $fatal(1, "bad link after MRET");
                links <= links + 1;
            end
        end
        if (trap) begin
            if ((!memory_test && !irq_test) || late_ack || epc !== (irq_test ? 32'h80000020 : 32'h8000011c) || returning !== (traps == 1))
                $fatal(1, "unexpected trap epc=%h mret=%b", epc, returning);
            irq <= 0;
            traps <= traps + 1;
        end
        if (i_take) i_reply <= 0;
        if (i_valid && i_ready) begin
            i_reply <= 1;
            i_tag <= i_user;
            i_data <= XLEN == 64 ? {code[i_addr[8:2]+1], code[i_addr[8:2]]} : code[i_addr[8:2]];
        end
        if (delay > 1 || (delay == 1 && d_take)) delay <= delay - 1;
        if (ack && d_take) acks <= acks + 1;
        if (memory_test && commit && next_pc == 32'h80000124 && acks != 65)
            $fatal(1, "FENCE after interrupt retired with %0d of 65 ACKs", acks);
        if (fence_test && commit && next_pc == 32'h80000088 && acks != 33)
            $fatal(1, "FENCE retired with %0d of 33 ACKs", acks);
        if (d_valid && !d_ready && stalls < 3) stalls <= stalls + 1;
        if (d_valid && d_ready) begin
            stalls <= 0;
            transactions <= transactions + 1;
            if (d_write && d_mask !== 'hf) $fatal(1, "bad write strobe %h", d_mask);
            if (d_write) begin
                if (stores != 0 && d_user !== store_tag) $fatal(1, "inconsistent store tag");
                store_tag <= d_user;
                stores <= stores + 1;
                if ((fence_test && stores == 31) || (memory_test && stores == 64)) release_cycle <= cycle + 12;
            end
            if (fence_test) begin
                if (transactions < 33) begin
                    if (d_write !== 1 || d_addr !== 512) $fatal(1, "expected store %0d", transactions);
                    if (stores - acks >= 32 && !(ack && d_take)) $fatal(1, "store credit overflow");
                end else begin
                    if (acks != 33 || delay != 0) $fatal(1, "load crossed a pending FENCE");
                    if (transactions > 34 || d_write !== 0 || d_addr !== (transactions == 33 ? 256 : 264))
                        $fatal(1, "unexpected load after FENCE");
                    d_tag <= d_user;
                    delay <= 16;
                end
            end else if (memory_test) begin
                if (transactions < 64) begin
                    if (d_write !== 1 || d_addr !== 512) $fatal(1, "expected store %0d", transactions);

                end else if (transactions == 64) begin
                    if (d_write !== 0 || d_addr !== 256) $fatal(1, "expected load");
                    d_tag <= d_user;
                    delay <= 12;
                end else if (transactions != 65 || d_addr !== 272 || d_write !== 1 || d_value !== 128)
                    $fatal(1, "wrong-path or repeated store %h, transactions=%0d", d_addr, transactions);
            end else case (transactions)
                0: if (d_write !== 1 || d_addr !== 256 || d_value[31:0] !== 17) $fatal(1, "initial store");
                1: begin
                    if (d_write !== 0 || d_addr !== 256) $fatal(1, "load");
                    d_tag <= d_user;
                    delay <= 12;
                end
                2: if (d_write !== 1 || d_addr !== 272 || d_value[31:0] !== RESULT)
                       $fatal(1, "wrong-path or incorrect store: %h = %h", d_addr, d_value);
                3: if (d_write !== 1 || d_addr !== 'h100000 || d_value[31:0] !== 'h5555) $fatal(1, "finisher");
                default: $fatal(1, "extra data request");
            endcase
        end
    end

    reg [XLEN-1:0] pc = 32'h80000000;
    task automatic retire(input [4:0] dest, input [XLEN-1:0] data, input integer step, input device);
        begin
            @(posedge clock);
            while (commit !== 1) @(posedge clock);
            pc = $signed(pc) + step;
            if (next_pc !== pc || rd !== dest || (dest != 0 && value !== data) || mmio !== device || csr !== 0)
                $fatal(1, "cycle %0d: expected next %h x%0d=%h, got %h x%0d=%h mmio=%b csr=%b",
                       cycle, pc, dest, data, next_pc, rd, value, mmio, csr);
        end
    endtask

    initial begin
        calls_test = $test$plusargs("calls");
        hints_test = $test$plusargs("hints");
        irq_test = $test$plusargs("priority");
        branch_test = $test$plusargs("branch");
        memory_test = $test$plusargs("mem");
        fence_test = $test$plusargs("fence");
        late_ack = $test$plusargs("ack");
        if ($test$plusargs("wave")) begin
            if (branch_test) $dumpfile("branch.vcd");
            else $dumpfile("trace.vcd");
            $dumpvars(0, tb);
        end
        if (calls_test) $readmemh("calls.hex", code, 0, 21);
        else if (hints_test) $readmemh("hints.hex", code, 0, 13);
        else if (irq_test) $readmemh("priority.hex", code, 0, 14);
        else if (branch_test) $readmemh("branch.hex", code, 0, 16);
        else if (memory_test) $readmemh("mem.hex", code, 0, 76);
        else if (fence_test) $readmemh("fence.hex", code, 0, 37);
        else $readmemh("code.hex", code, 0, WORDS-1);
        repeat (4) @(negedge clock);
        reset_n = 1;
        if (irq_test) begin
            do @(negedge clock); while (!(dut.back.int_0.path_issue_valid && dut.back.int_0.path_issue_bits_pc == 32'h80000024));
            irq = 128;
            do @(posedge clock); while (!(commit && rd == 9));
            if (links != 1 || traps != 2 || value !== 32'h80000029) $fatal(1, "bad IRQ recovery");
            $display("BRANCH_IRQ PASS cycle=%0d", cycle);
            $finish;
        end
        if (calls_test) begin
            retire(8, 4, 4, 0);
            for (integer i = 3; i >= 0; i = i - 1) begin
                for (integer j = 0; j < 2; j = j + 1) begin
                    retire(1, 32'h80000008 + 4*j, 24 - 4*j, 0);
                    retire(5, 32'h80000020, 32, 0);
                    repeat (6) retire(0, 0, 4, 0);
                    retire(0, 0, -52, 0);
                    repeat (6) retire(0, 0, 4, 0);
                    retire(0, 0, -48 + 4*j, 0);
                end
                retire(8, i, 4, 0);
                retire(0, 0, i == 0 ? 4 : -12, 0);
            end
            retire(9, 1, 4, 0);
            $display("RAS_CALLS PASS cycle=%0d misses=%0d gaps=%0d", cycle, return_misses, return_gaps);
            $finish;
        end
        if (hints_test) begin
            retire(1, 32'h80000000, 4, 0);
            retire(1, 32'h80000008, 12, 0);
            retire(5, 32'h80000014, -8, 0);
            retire(0, 0, 12, 0);
            retire(6, 32'h80000014, 4, 0);
            retire(0, 0, 8, 0);
            retire(1, 32'h80000024, 8, 0);
            retire(0, 0, -4, 0);
            retire(0, 0, 12, 0);
            retire(9, 1, 4, 0);
            if (hints != 7) $fatal(1, "expected seven hint checks, got %0d", hints);
            $display("RAS_HINTS PASS");
            $finish;
        end
        if (branch_test) begin
            retire(2, 32'h80000000, 4, 0);
            retire(3, 42, 4, 0);
            retire(4, 6, 4, 0);
            retire(6, 7, 4, 0);
            retire(1, 32'h80000014, 16, 0);
            retire(5, 32'h80000024, 16, 0);
            retire(7, 8, 4, 0);
            retire(0, 0, -16, 0);
            retire(8, 9, 4, 0);
            retire(0, 0, -20, 0);
            retire(9, 10, 4, 0);
            retire(0, 0, 36, 0);
            retire(10, 11, 4, 0);
            if (redirects != (EARLY_JAL ? 3 : 5) || (HAS_M && QUEUED && !early))
                $fatal(1, "unexpected redirect count or late recovery: %0d early=%b", redirects, early);
            $display("BRANCH_RECOVERY PASS cycle=%0d", cycle);
            $finish;
        end
        if (fence_test) begin
            repeat (33) retire(0, 0, 4, 0);
            if (acks == 33) $fatal(1, "store retirement incorrectly waited for write drain");
            retire(0, 0, 4, 0);
            retire(6, 17, 4, 0);
            retire(0, 0, 4, 0);
            retire(7, 17, 4, 0);
            if (transactions != 35 || acks != 33) $fatal(1, "wrong request or ACK count");
            $display("FENCE_ORDER PASS cycle=%0d", cycle);
            $finish;
        end
        if (memory_test) begin
            do @(posedge clock); while (!(commit && rd == 6));
            if (value !== 17) $fatal(1, "load completed with %h, want 17", value);
            do @(posedge clock); while (!(commit && rd == 7));
            if (value !== 18 || traps != (late_ack ? 0 : 2)) $fatal(1, "bad resume: x7=%h traps=%0d", value, traps);
            repeat (8) @(posedge clock);
            if (transactions != 66 || acks != 65) $fatal(1, "requests=%0d ACKs=%0d", transactions, acks);
            $display("MEM_ORDER PASS cycle=%0d", cycle);
            $finish;
        end
        if ($test$plusargs("reset")) begin
            @(negedge reset_n);
            @(posedge reset_n);
            transactions = 0;
            x5_issues = 0;
            load_retired = 0;
            stalls = 0;
            i_reply = 0;
        end
        retire(1, 6, 4, 0);
        retire(2, 7, 4, 0);
        retire(3, 17, 4, 0);
        retire(0, 0, 4, 0);
        retire(4, 17, 4, 0);
        retire(5, 5, 4, 0);
        retire(5, 8, 4, 0);
        retire(6, 25, 4, 0);
        retire(0, 0, 12, 0);
        if (HAS_M) begin
            retire(7, 42, 4, 0);
            retire(8, 15, 4, 0);
            retire(9, 48, 4, 0);
            retire(10, 49, 4, 0);
            retire(11, 57, 4, 0);
            retire(12, 7, 4, 0);
            retire(13, 97, 4, 0);
        end
        retire(14, RESULT, 4, 0);
        if (XLEN == 64) begin
            retire(15, RESULT << 32, 4, 0);
            retire(16, 25, 4, 0);
        end
        retire(0, 0, 4, 0);
        retire(17, 'h100000, 4, 0);
        retire(18, 'h5000, 4, 0);
        retire(18, 'h5555, 4, 0);
        retire(0, 0, 4, 1);
        wait (transactions == 4);
        repeat (4) @(posedge clock);
        if (acks != stores) $fatal(1, "missing store ACK");
        if (QUEUED && EXECUTE && x5_issues < 2) $fatal(1, "x5 rewrite waited for unrelated load");
        if (QUEUED && EXECUTE && XLEN == 32 && !HAS_M && RAS_DEPTH == 0 && addi_cycle != lui_cycle + 1)
            $fatal(1, "dependent x18 rewrite stalled at %0d -> %0d", lui_cycle, addi_cycle);
        if (HAS_M && QUEUED && (!add_overlap || !div_overlap)) $fatal(1, "independent ADD did not overlap MUL/DIV");
        $display("ISSUE_ORDER PASS cycle=%0d", cycle);
        $finish;
    end
endmodule
