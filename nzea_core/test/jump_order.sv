module jump_order #(parameter XLEN = 32, JAL = 1, PAIR = 1);
    reg clock = 0, resetN = 0, ready = 1, flush = 0, valid = 0;
    reg [XLEN-1:0] data;
    reg [3*XLEN+5:0] user;
    wire [3*XLEN+5:0] request;
    wire [XLEN-1:0] prediction;
    wire delivered, requesting;
    localparam [XLEN-1:0] A = 'h80001000, IRQ = 'h80004000;
    localparam [31:0] AUIPC = 32'hfffff097, JALR = 32'hffd080e7, BACK = 32'hffdff06f;
    always #5 clock = ~clock;
    Ifu dut(.clock(clock), .resetN(resetN), .ibus_req_ready(1'b0), .ibus_req_valid(requesting),
        .ibus_req_bits_user(request), .ibus_resp_valid(valid), .ibus_resp_bits_data(data),
        .ibus_resp_bits_user(user), .ibus_resp_bits_id(1'b0), .redirect_valid(flush),
        .redirect_next_pc(IRQ), .bp_update_valid(1'b0), .bp_update_bits_ras_push(1'b0),
        .bp_update_bits_ras_pop(1'b0), .bp_update_bits_ras_link({XLEN{1'b0}}),
        .bp_update_bits_pc({XLEN{1'b0}}), .bp_update_bits_taken(1'b0),
        .bp_update_bits_target({XLEN{1'b0}}), .bp_update_bits_pht_count(2'b0), .ras_clear(1'b0),
        .out_ready(ready), .out_valid(delivered), .out_bits_next_pc(prediction));

    task automatic send(input [XLEN-1:0] pc, input [31:0] inst, input [XLEN-1:0] pred, expected);
        reg [XLEN-1:0] fall;
        begin
            valid = 1;
            fall = pc + 4;
            user = {2'b0, pc, fall, pred, request[3:0]};
            data = {XLEN{1'b0}} | inst;
            if (XLEN == 64 && pc[2]) data = data << 32;
            #1;
            if (delivered !== 1 || prediction !== expected)
                $fatal(1, "pc=%h inst=%h got=%h expected=%h delivered=%b", pc, inst, prediction, expected, delivered);
            @(negedge clock);
        end
    endtask

    task automatic corrected(input [XLEN-1:0] target, input interrupt);
        begin
            flush = interrupt;
            #1;
            if (delivered !== 0 || requesting !== 0) $fatal(1, "younger fetch escaped");
            @(negedge clock);
            flush = 0;
            #1;
            if (delivered !== 0 || request[2*XLEN+4 +: XLEN] !== (interrupt ? IRQ : target))
                $fatal(1, "wrong PC or stale response after correction");
        end
    endtask

    initial begin
        @(negedge clock);
        resetN = 1;
        send(A, AUIPC, A+4, A+4);
        ready = 0;
        send(A+4, JALR, A+8, PAIR ? A-'h1004 : A+8);
        ready = 1;
        send(A+4, JALR, A+8, PAIR ? A-'h1004 : A+8);
        if (PAIR) corrected(A-'h1004, 0);
        send(A, AUIPC, A+4, A+4);
        send(A+4, 32'h000100e7, A+8, A+8);
        send(A, AUIPC, A+4, A+4);
        send(A+4, JALR, IRQ, IRQ);
        send(A, AUIPC, A+4, A+4);
        flush = 1;
        @(negedge clock);
        flush = 0;
        send(A+4, JALR, A+8, A+8);
        send(A, 32'h004000ef, A+4, A+4);
        send(A, BACK, A+4, JAL ? A-4 : A+4);
        if (JAL) corrected(A-4, 0);
        send(A, AUIPC, A+4, A+4);
        send(A+4, JALR, A+8, PAIR ? A-'h1004 : A+8);
        if (PAIR) corrected(A-'h1004, 1);
        $display("JUMP_ORDER PASS");
        $finish;
    end
endmodule
