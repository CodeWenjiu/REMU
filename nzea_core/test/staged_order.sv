module staged_order #(parameter XLEN = 32, EARLY = 0);
    localparam U = 3*XLEN+6;
    localparam [XLEN-1:0] A = 'h80000000, IRQ = A + 'h400;
    localparam [31:0] BACK = 32'hfe000ee3;
    reg clock = 0, resetN = 0, fetch = 0, valid = 0, ready = 1, flush = 0, issued = 0, train = 0, taken = 0;
    reg [XLEN-1:0] restart = A, writer = A, data = BACK;
    reg [U-1:0] response, younger;
    wire [U-1:0] request;
    wire [XLEN-1:0] prediction;
    wire requesting, delivered;
    always #5 clock = ~clock;
    Ifu dut(.clock(clock), .resetN(resetN), .ibus_req_ready(fetch), .ibus_req_valid(requesting),
        .ibus_req_bits_user(request), .ibus_resp_valid(valid), .ibus_resp_bits_data(data),
        .ibus_resp_bits_user(response), .ibus_resp_bits_id(1'b0), .redirect_valid(flush),
        .redirect_next_pc(restart), .bp_update_valid(train), .bp_update_bits_conditional(1'b1),
        .bp_update_bits_pc(writer), .bp_update_bits_taken(taken), .bp_update_bits_target(A-4),
        .bp_update_bits_pht_count(2'b0), .issued(issued), .out_ready(ready), .out_valid(delivered),
        .out_bits_next_pc(prediction));

    task automatic issue_fetch;
        begin
            fetch = 1;
            #1;
            if (!requesting || request[2*XLEN+4 +: XLEN] !== A || request[4 +: XLEN] !== A+4)
                $fatal(1, "expected sequential fast prediction");
            response = request;
            @(negedge clock);
            fetch = 0;
        end
    endtask

    task automatic answer(input [XLEN-1:0] target);
        begin
            valid = 1;
            #1;
            if (delivered !== 1 || prediction !== target) $fatal(1, "got %h expected %h", prediction, target);
            @(negedge clock);
            valid = 0;
        end
    endtask

    initial begin
        repeat (2) @(negedge clock);
        resetN = 1;
        issue_fetch();
        answer(A+4);
        issued = 1;
        @(negedge clock);
        issued = 0;
        flush = 1;
        @(negedge clock);
        flush = 0;
        train = 1;
        taken = 1;
        @(negedge clock);
        writer = A+8;
        taken = 0;
        repeat (2) @(negedge clock);
        train = 0;
        repeat (2) @(negedge clock);

        issue_fetch();
        fetch = 1;
        younger = request;
        if (EARLY) begin
            @(negedge clock);
            fetch = 0;
        end
        ready = 0;
        answer(A-4);
        fetch = 0;
        if (requesting !== 0) $fatal(1, "snapshot queue overflow");
        repeat (2) begin
            if (EARLY && (request[3:0] !== response[3:0] || request[2*XLEN+4 +: XLEN] !== A-4))
                $fatal(1, "stalled correction changed epoch or lost target");
            answer(A-4);
        end
        ready = 1;
        answer(A-4);
        valid = 1;
        response = younger;
        #1;
        if (delivered || requesting !== EARLY[0]) $fatal(1, "bad restart handshake");
        if (EARLY && request[2*XLEN+4 +: XLEN] !== A-4) $fatal(1, "late restart");
        @(negedge clock);
        if (delivered || request[2*XLEN+4 +: XLEN] !== A-4) $fatal(1, "stale response or bad restart");
        valid = 0;
        flush = 1;
        @(negedge clock);
        flush = 0;
        issue_fetch();
        answer(A-4);
        flush = 1;
        restart = IRQ;
        @(negedge clock);
        flush = 0;
        if (request[2*XLEN+4 +: XLEN] !== IRQ) $fatal(1, "override won over redirect");
        $display("STAGED_ORDER PASS");
        $finish;
    end
endmodule
