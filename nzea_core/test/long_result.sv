module long_result #(
    parameter integer XLEN = 32, OP_WIDTH = 1, MUL_OP = -1, MULH_OP = -1, DIV_OP = -1
);
    localparam [XLEN-1:0] MIN_INT = {1'b1, {(XLEN-1){1'b0}}};
    reg clock = 0, resetN = 0;
    always #5 clock = ~clock;
    integer cycle = 0;
    reg valid = 0, ready = 1, kill = 0;
    reg [OP_WIDTH-1:0] op = 0;
    reg [XLEN-1:0] a = 0, b = 0;
    reg [1:0] tag = 0;
    wire accepted, done, result_valid;
    wire [1:0] result_tag;
    wire [XLEN-1:0] result_data;

    IntPath dut (
        .clock(clock), .resetN(resetN), .memDrained(1'b1),
        .path_issue_valid(valid), .path_issue_first(valid),
        .path_issue_bits_pc(XLEN'(0)), .path_issue_bits_next_pc(XLEN'(0)),
        .path_issue_bits_fall_through(XLEN'(0)), .path_issue_bits_pht_count(2'b0),
        .path_issue_bits_backend(1'b0), .path_issue_bits_op(op),
        .path_issue_bits_rd_index(5'b0), .path_issue_bits_csr_type(3'b0),
        .path_issue_bits_src_0(a), .path_issue_bits_src_1(b),
        .path_issue_bits_src_2(XLEN'(0)), .path_issue_bits_src_3(XLEN'(0)),
        .path_done(done), .long_ready(ready), .long_tag(tag), .long_kill(kill),
        .long_accepted(accepted), .long_result_valid(result_valid),
        .long_result_bits_tag(result_tag), .long_result_bits_data(result_data)
    );

    task automatic tick(input integer want_tag = -1, input [XLEN-1:0] want_data = 0);
        begin
            @(posedge clock);
            cycle = cycle + 1;
            if (accepted !== (valid && ready && !kill) || done !== 0)
                $fatal(1, "cycle %0d op=%h valid=%b ready=%b kill=%b accepted=%b done=%b",
                       cycle, op, valid, ready, kill, accepted, done);
            if (result_valid !== (want_tag >= 0) ||
                (want_tag >= 0 && (result_tag !== want_tag[1:0] || result_data !== want_data)))
                $fatal(1, "cycle %0d expected tag=%0d data=%h, got valid=%b tag=%d data=%h",
                       cycle, want_tag, want_data, result_valid, result_tag, result_data);
            @(negedge clock);
            valid = 0;
        end
    endtask

    task automatic issue(input integer operation, input [1:0] slot, input [XLEN-1:0] lhs, rhs);
        begin
            valid = 1;
            op = operation;
            tag = slot;
            a = lhs;
            b = rhs;
            tick();
        end
    endtask

    task automatic collide();
        begin
            issue(MUL_OP, 2, 8, 9);
            tick();
            issue(DIV_OP, 3, 17, 0);
            tick(2, 72);
        end
    endtask

    initial begin
        if (MUL_OP < 0 || MULH_OP < 0 || DIV_OP < 0) $fatal(1, "missing packed IntPath ops");
        repeat (4) @(negedge clock);
        resetN = 1;

        issue(MUL_OP, 0, 6, 7);
        issue(MULH_OP, 1, 5, MIN_INT);
        issue(MUL_OP, 2, -7, 9);
        tick(0, 42);
        tick(1, -3);
        tick(2, -63);

        collide();
        tick(3, -1);
        repeat (4) tick();

        collide();
        kill = 1;
        issue(MUL_OP, 0, 11, 13);
        kill = 0;
        issue(DIV_OP, 3, 19, 0);
        tick(3, -1);
        repeat (3) tick();

        issue(MUL_OP, 0, 3, 7);
        issue(MUL_OP, 1, 4, 8);
        issue(DIV_OP, 2, 100, 5);
        kill = 1;
        issue(DIV_OP, 3, 23, 0);
        kill = 0;
        issue(MUL_OP, 1, 9, 11);
        repeat (2) tick();
        tick(1, 99);

        ready = 0;
        issue(MUL_OP, 2, 7, 8);
        issue(DIV_OP, 3, 31, 0);
        ready = 1;
        repeat (XLEN + 2) tick();

        $display("LONG_RESULT PASS");
        $finish;
    end
endmodule
