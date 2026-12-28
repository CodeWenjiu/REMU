module jump_order #(parameter XLEN = 32, JAL = 1, PAIR = 1);
    localparam [XLEN-1:0] A = 'h80001000, IRQ = 'h80004000, WORD_MASK = ~(XLEN/8-1);
    localparam [XLEN-1:0] PAIR_TARGET = A-'h1004;
    localparam [31:0] AUIPC = 32'hfffff097, JALR = 32'hffd080e7, BACK = 32'hffdff06f, NOP = 32'h00000013;
    reg clock = 0, reset_n = 0, fetch = 0, ready = 1, flush = 0, valid = 0, train = 0;
    reg [XLEN-1:0] restart = A, data = 0;
    reg [3:0] epoch = 0, response, tag, younger, stale;
    wire [3:0] request;
    wire [XLEN-1:0] addr, pc, prediction;
    wire [31:0] inst;
    wire delivered, requesting, resp_ready;
    always #5 clock = ~clock;
    Ifu dut(.clock(clock), .reset_n(reset_n), .ibus_req_ready(fetch), .ibus_req_valid(requesting),
        .ibus_req_bits_addr(addr), .ibus_req_bits_user(request), .ibus_resp_ready(resp_ready),
        .ibus_resp_valid(valid), .ibus_resp_bits_data(data), .ibus_resp_bits_user(response),
        .ibus_resp_bits_id(1'b0), .redirect_valid(flush), .redirect_next_pc(restart),
        .bp_update_valid(train), .bp_update_bits_ras_push(1'b0),
        .bp_update_bits_ras_pop(1'b0), .bp_update_bits_ras_link({XLEN{1'b0}}),
        .bp_update_bits_pc(A+XLEN'(4)), .bp_update_bits_taken(1'b1),
        .bp_update_bits_target(IRQ), .bp_update_bits_pht_count(2'b01), .ras_clear(1'b0),
        .out_ready(ready), .out_valid(delivered), .out_bits_pc(pc), .out_bits_inst(inst),
        .out_bits_next_pc(prediction));

    task automatic check_request(input [XLEN-1:0] at);
        if (requesting !== 1 || addr !== (at & WORD_MASK) || request !== epoch)
            $fatal(1, "fetch %h epoch=%h: valid=%b addr=%h user=%h", at, epoch, requesting, addr, request);
    endtask

    task automatic issue_fetch(input [XLEN-1:0] at, output [3:0] user);
        begin
            fetch = 1;
            @(posedge clock);
            check_request(at);
            user = request;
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

    task automatic answer(input [3:0] user, input [XLEN-1:0] at, input [31:0] word, input [XLEN-1:0] expected);
        begin
            response = user;
            data = XLEN'(word) << ((XLEN == 64 && at[2]) ? 32 : 0);
            valid = 1;
            @(posedge clock);
            if (resp_ready !== ready || delivered !== 1 || pc !== at || inst !== word || prediction !== expected)
                $fatal(1, "pc=%h inst=%h got=%h expected=%h ready=%b valid=%b",
                    pc, inst, prediction, expected, resp_ready, delivered);
            @(negedge clock);
            if (ready) valid = 0;
        end
    endtask

    task automatic speculate(input [XLEN-1:0] fall);
        begin
            issue_fetch(fall, younger);
            issue_fetch(fall+4, stale);
        end
    endtask

    task automatic pair(input [31:0] jump, input [XLEN-1:0] fast, expected, input stall);
        reg [3:0] first, second;
        begin
            redirect(A);
            issue_fetch(A, first);
            issue_fetch(A+4, second);
            check_request(fast);
            if (fast != expected) speculate(fast);
            answer(first, A, AUIPC, A+4);
            if (stall) begin
                ready = 0;
                answer(second, A+4, jump, expected);
                ready = 1;
            end
            answer(second, A+4, jump, expected);
            if (fast == expected) check_request(fast);
        end
    endtask

    task automatic corrected(input [XLEN-1:0] target, input interrupt);
        reg [XLEN-1:0] dest;
        reg [3:0] resumed;
        begin
            dest = interrupt ? IRQ : target;
            restart = IRQ;
            flush = interrupt;
            valid = 1;
            data = {XLEN/32{NOP}};
            response = younger;
            @(posedge clock);
            if (resp_ready !== 1 || delivered !== 0 || requesting !== 0 || request !== epoch)
                $fatal(1, "younger fetch escaped");
            @(negedge clock);
            flush = 0;
            epoch = epoch + 1'b1;
            response = stale;
            fork
                issue_fetch(dest, resumed);
                begin
                    @(posedge clock);
                    if (resp_ready !== 1 || delivered !== 0) $fatal(1, "stale response after correction");
                end
            join
            answer(resumed, dest, NOP, dest+4);
        end
    endtask

    initial begin
        @(negedge clock);
        reset_n = 1;
        pair(JALR, A+8, PAIR ? PAIR_TARGET : A+8, 1);
        if (PAIR) corrected(PAIR_TARGET, 0);
        pair(32'h000100e7, A+8, A+8, 0);

        redirect(A);
        issue_fetch(A, tag);
        answer(tag, A, AUIPC, A+4);
        redirect(A+4);
        issue_fetch(A+4, tag);
        answer(tag, A+4, JALR, A+8);
        check_request(A+8);

        redirect(A);
        issue_fetch(A, tag);
        answer(tag, A, 32'h004000ef, A+4);
        check_request(A+4);
        redirect(A);
        issue_fetch(A, tag);
        if (JAL) speculate(A+4);
        answer(tag, A, BACK, JAL ? A-4 : A+4);
        if (JAL) corrected(A-4, 0);
        else check_request(A+4);

        pair(JALR, A+8, PAIR ? PAIR_TARGET : A+8, 0);
        if (PAIR) corrected(PAIR_TARGET, 1);

        train = 1;
        @(negedge clock);
        train = 0;
        pair(JALR, IRQ, IRQ, 0);
        issue_fetch(IRQ, tag);
        answer(tag, IRQ, NOP, IRQ+4);
        $display("JUMP_ORDER PASS");
        $finish;
    end
endmodule
