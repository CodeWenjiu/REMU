module ways_order #(parameter XLEN = 32, PIPE = 0);
    localparam [XLEN-1:0] A = 'h100, B = 'h110, C = 'h120, E = 'h130, D = A | (1 << (XLEN-1));
    reg clock = 0, reset_n = 0;
    reg [XLEN-1:0] lookup_pc, update_pc, update_target;
    reg update_valid, update_jump;
    wire pred_hit;
    wire [XLEN-1:0] pred_target;
    Btb dut (.*);
    always #5 clock = ~clock;

    task automatic check(input [XLEN-1:0] reader, expected, writer, target, input jump);
        begin
            lookup_pc = reader;
            update_pc = writer;
            update_target = target;
            update_valid = target != 0;
            update_jump = jump;
            @(negedge clock);
            if (pred_hit !== (expected != 0) || (expected != 0 && pred_target !== expected))
                $fatal(1, "lookup %h expected %h got hit=%b target=%h", reader, expected, pred_hit, pred_target);
        end
    endtask

    initial begin
        repeat (2) check(A, 0, 0, 0, 0);
        reset_n = 1;
        check(A, 0, A, 'h400, 0);
        if (PIPE) begin
            check(A, 0, A, 'h404, 0);
            check(A, 'h400, B, 'h500, 0);
            check(A, 'h404, C, 'h600, 0);
            check(B, 'h500, D, 'h700, 0);
            check(C, 'h600, E, 'h800, 1);
            check(D, 'h700, E, 'h800, 0);
            check(A, 'h404, A, 'h900, 0);
            check(A, 0, A, 'h904, 0);
            check(A, 'h900, 0, 0, 0);
            check(A, 'h904, 0, 0, 0);
            check(B, 0, 0, 0, 0);
            check(C, 'h600, 0, 0, 0);
            check(E, 'h800, 0, 0, 0);
            check(D, 'h700, D, 'ha00, 0);
        end else begin
            check(A, 'h400, B, 'h500, 0);
            check(B, 'h500, A, 'h600, 0);
            check(A, 'h600, C, 'h700, 1);
            check(C, 0, 0, 0, 0);
            check(A, 'h600, C, 'h700, 0);
            check(A, 0, 0, 0, 0);
            check(B, 'h500, 0, 0, 0);
            check(C, 'h700, D, 'h800, 0);
            check(B, 0, 0, 0, 0);
            check(D, 'h800, 0, 0, 0);
            check(A, 0, 0, 0, 0);
        end
        reset_n = 0;
        check(D, 0, 0, 0, 0);
        reset_n = 1;
        check(D, 0, 0, 0, 0);
        $display("WAYS_ORDER PASS");
        $finish;
    end
endmodule
