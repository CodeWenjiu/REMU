module staged_order #(parameter XLEN = 32, EARLY = 0);
    localparam [XLEN-1:0] A = 'h80000000, IRQ = A + 'h400, WORD_MASK = ~(XLEN/8-1);
    localparam [31:0] BACK = 32'hfe000ee3, NOP = 32'h00000013;
    reg clock = 0, reset_n = 0, fetch = 0, valid = 0, ready = 1, flush = 0, issued = 0, train = 0, taken = 0;
    reg [XLEN-1:0] restart = A, writer = A, data = 0;
    reg [3:0] epoch = 0, response, branch, younger, stale, resumed;
    wire [3:0] request;
    wire [XLEN-1:0] addr, pc, prediction;
    wire [31:0] inst;
    wire [1:0] count;
    wire requesting, resp_ready, delivered;
    always #5 clock = ~clock;
    Ifu dut(.clock(clock), .reset_n(reset_n), .ibus_req_ready(fetch), .ibus_req_valid(requesting),
        .ibus_req_bits_addr(addr), .ibus_req_bits_user(request), .ibus_resp_ready(resp_ready),
        .ibus_resp_valid(valid), .ibus_resp_bits_data(data),
        .ibus_resp_bits_user(response), .ibus_resp_bits_id(1'b0), .redirect_valid(flush),
        .redirect_next_pc(restart), .bp_update_valid(train), .bp_update_bits_conditional(1'b1),
        .bp_update_bits_pc(writer), .bp_update_bits_taken(taken), .bp_update_bits_target(A-XLEN'(4)),
        .bp_update_bits_pht_count(2'b0), .issued(issued), .out_ready(ready), .out_valid(delivered),
        .out_bits_pc(pc), .out_bits_inst(inst), .out_bits_next_pc(prediction), .out_bits_pht_count(count));

    task automatic check_request(input [XLEN-1:0] at);
        if (requesting !== 1 || addr !== (at & WORD_MASK) || request !== epoch)
            $fatal(1, "fetch %h epoch=%h: valid=%b addr=%h user=%h", at, epoch, requesting, addr, request);
    endtask

    task automatic issue_fetch(input [XLEN-1:0] at, output [3:0] tag);
        begin
            fetch = 1;
            @(posedge clock);
            check_request(at);
            tag = request;
            @(negedge clock);
            fetch = 0;
        end
    endtask

    task automatic redirect(input [XLEN-1:0] target);
        begin
            restart = target;
            flush = 1;
            @(negedge clock);
            flush = 0;
            epoch = epoch + 1'b1;
            #1;
            check_request(target);
        end
    endtask

    task automatic answer(input [3:0] tag, input [XLEN-1:0] at, input [31:0] word,
                          input [XLEN-1:0] target, input [1:0] expected_count);
        begin
            response = tag;
            data = XLEN'(word) << ((XLEN == 64 && at[2]) ? 32 : 0);
            valid = 1;
            @(posedge clock);
            if (resp_ready !== ready || delivered !== 1 || pc !== at || inst !== word ||
                prediction !== target || count !== expected_count)
                $fatal(1, "pc=%h inst=%h got=%h count=%h expected=%h count=%h ready=%b valid=%b",
                    pc, inst, prediction, count, target, expected_count, resp_ready, delivered);
            @(negedge clock);
            if (ready) valid = 0;
        end
    endtask

    task automatic discard(input [3:0] tag, input expect_request);
        begin
            response = tag;
            data = {XLEN/32{NOP}};
            valid = 1;
            @(posedge clock);
            if (resp_ready !== 1 || delivered !== 0 || request !== epoch || requesting !== expect_request)
                $fatal(1, "bad restart handshake: epoch=%h response=%h requesting=%b delivered=%b",
                    request, tag, requesting, delivered);
            @(negedge clock);
            valid = 0;
        end
    endtask

    initial begin
        repeat (2) @(negedge clock);
        reset_n = 1;
        issue_fetch(A, branch);
        check_request(A+4);
        answer(branch, A, BACK, A+4, 0);
        issued = 1;
        @(negedge clock);
        issued = 0;
        redirect(A);
        train = 1;
        taken = 1;
        @(negedge clock);
        writer = A+8;
        taken = 0;
        repeat (2) @(negedge clock);
        train = 0;
        repeat (2) @(negedge clock);

        issue_fetch(A, branch);
        if (EARLY) begin
            issue_fetch(A+4, younger);
            if (requesting !== 0) $fatal(1, "snapshot queue overflow");
        end
        ready = 0;
        fork
            if (!EARLY) issue_fetch(A+4, younger);
            answer(branch, A, BACK, A-4, 1);
        join
        repeat (2) begin
            if (requesting !== 0) $fatal(1, "snapshot queue overflow");
            if (request !== branch || (EARLY && addr !== ((A-4) & WORD_MASK)))
                $fatal(1, "stalled correction changed epoch or lost target");
            answer(branch, A, BACK, A-4, 1);
        end
        ready = 1;
        fork
            if (!EARLY) issue_fetch(A+8, stale);
            answer(branch, A, BACK, A-4, 1);
        join

        // Registered restart drains one younger response before the epoch changes.
        if (!EARLY) discard(younger, 0);
        epoch = epoch + 1'b1;
        fork
            issue_fetch(A-4, resumed);
            discard(EARLY ? younger : stale, 1);
        join
        answer(resumed, A-4, NOP, A, 0);

        // A and A+4 share an RV64 bus address. Non-branches expose the saved fast prediction without correction.
        issue_fetch(A, branch);
        issue_fetch(A+4, younger);
        answer(branch, A, NOP, A+4, 1);
        answer(younger, A+4, NOP, A+8, 0);

        redirect(A);
        issue_fetch(A, branch);
        check_request(A+4);
        answer(branch, A, BACK, A-4, 1);
        if (EARLY) begin
            epoch = epoch + 1'b1;
            check_request(A-4);
        end
        redirect(IRQ);
        issue_fetch(IRQ, resumed);
        answer(resumed, IRQ, NOP, IRQ+4, 1);
        $display("STAGED_ORDER PASS");
        $finish;
    end
endmodule
