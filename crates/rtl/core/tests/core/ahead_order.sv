module ahead_order #(parameter XLEN = 32, SET_BITS = 2);
    localparam [XLEN-1:0] LAST = {XLEN{1'b1}} - 3;
    reg clock = 0, reset_n = 0, update_valid = 0, update_jump = 0;
    reg [XLEN-1:0] lookup_pc = 0, update_pc = 0, update_target = 0;
    reg [SET_BITS-1:0] ahead_index = 0;
    wire pred_hit;
    wire [SET_BITS-1:0] pred_index;
    wire [XLEN-1:0] pred_target;
    Btb dut (.*);
    always #5 clock = ~clock;

    function automatic [SET_BITS-1:0] slot(input [XLEN-1:0] pc);
        slot = pc[2 +: SET_BITS] ^ pc[2+SET_BITS +: SET_BITS];
    endfunction

    task automatic check(input [XLEN-1:0] pc, hint, target, input hit);
        begin
            lookup_pc = pc;
            ahead_index = slot(hint);
            @(negedge clock);
            if (pred_hit !== hit || (hit && (pred_target !== target || pred_index !== slot(target))))
                $fatal(1, "pc=%h hint=%h got=%b %h expected=%b %h", pc, hint, pred_hit, pred_target, hit, target);
        end
    endtask

    task automatic train(input [XLEN-1:0] pc, target);
        begin
            update_pc = pc;
            update_target = target;
            update_valid = 1;
            @(negedge clock);
            update_valid = 0;
        end
    endtask

    initial begin
        repeat (2) @(negedge clock);
        reset_n = 1;
        train('h100, 'h900);
        check('h100, 'h100, 0, 0);
        check('h100, 'h100, 'h900, 1);
        check('h104, 'h100, 0, 0);
        check('h100, 'h104, 0, 0);
        check('h100, 'h500, 'h900, 1);
        check('h500, 'h100, 0, 0);
        train('h100, 'h904);
        check('h100, 'h100, 'h900, 1);
        check('h100, 'h100, 'h904, 1);
        train('h3ff8, 'h4004);
        train('h4000, 'h3000);
        check('h3ff8, 'h3ff8, 'h4004, 1);
        check('h4000, 'h4000, 'h3000, 1);
        train(LAST, 0);
        train(0, LAST);
        check(LAST, LAST, 0, 1);
        check(0, 0, LAST, 1);
        reset_n = 0;
        check(0, 0, 0, 0);
        $display("AHEAD_ORDER PASS");
        $finish;
    end
endmodule
