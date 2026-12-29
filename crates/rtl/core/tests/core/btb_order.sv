module btb_order #(parameter XLEN = 32);
    reg clock = 0, reset_n = 0, update_valid;
    reg [XLEN-1:0] lookup_pc, update_pc, update_target;
    wire pred_hit;
    wire [XLEN-1:0] pred_target;
    localparam [XLEN-1:0] A = 'h100, B = 'h110, C = 'h120, OTHER = 'h104;
    localparam [XLEN-1:0] ALIAS = A | (1 << (XLEN - 1));

    always #5 clock = ~clock;
    Btb dut (.*);

    task automatic tick(input [XLEN-1:0] lookup, writer, target, expected);
        begin
            lookup_pc = lookup;
            update_valid = writer != 0;
            update_pc = writer;
            update_target = target;
            @(negedge clock);
            if (pred_hit !== (expected != 0) || (expected != 0 && pred_target !== expected))
                $fatal(1, "at %0t lookup=%h expected=%h hit=%b target=%h", $time, lookup, expected, pred_hit, pred_target);
        end
    endtask

    initial begin
        tick(A, 0, 0, 0);
        reset_n = 1;
        tick(C, C, 'h500, 0);
        tick(C, A, 'h200, 'h500);
        tick(A, B, 'h300, 'h200);
        tick(B, 0, 0, 0);
        tick(A, B, 'h304, 'h200);
        tick(B, B, 'h308, 'h304);
        tick(B, OTHER, 'h400, 'h308);
        repeat (7) begin
            tick(B, A, 'h200, 'h308);
            tick(B, C, 'h500, 'h308);
        end
        tick(B, A, 'h200, 'h308);
        tick(B, C, 'h500, 'h308);
        tick(C, 0, 0, 'h500);
        tick(OTHER, 0, 0, 'h400);
        reset_n = 0;
        tick(C, C, 'h600, 0);
        reset_n = 1;
        tick(C, A, 'h200, 0);
        tick(A, A, 'h200, 'h200);
        tick(ALIAS, ALIAS, 'h700, 0);
        tick(A, 0, 0, 0);
        tick(ALIAS, 0, 0, 'h700);
        $display("BTB_ORDER PASS");
        $finish;
    end
endmodule
