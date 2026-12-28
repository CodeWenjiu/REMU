module direction_order #(parameter XLEN = 32, TAGGED = 0, PIPE = 0);
    localparam H = TAGGED ? 2 : 5;
    localparam E = TAGGED ? 6 : 5;
    localparam [XLEN-1:0] A = 'h100, B = 'h110, TARGET = 'h600;
    reg clock = 0, reset_n = 0;
    reg [XLEN-1:0] lookup_pc = A, fall_through = A + 4, update_bits_pc = A, update_bits_target = TARGET;
    reg update_valid = 0, update_bits_conditional = 1, update_bits_taken = 0;
    reg [1:0] update_bits_pht_count = 0;
    reg [E-1:0] training = 0;
    wire [E-1:0] evidence;
    wire [1:0] pred_count;
    wire [XLEN-1:0] pred_next_pc;
    always #5 clock = ~clock;
    Bpu dut (.*);

    task automatic tick(input valid, conditional, taken, input [XLEN-1:0] writer);
        begin
            update_valid = valid;
            update_bits_conditional = conditional;
            update_bits_taken = taken;
            update_bits_pc = writer;
            @(negedge clock);
        end
    endtask

    initial begin
        repeat (2) tick(0, 0, 0, A);
        reset_n = 1;
        tick(1, 0, 1, B);
        lookup_pc = B;
        fall_through = B + 4;
        repeat (3) tick(0, 0, 0, A);
        if (evidence[H-1:0] !== 0 || pred_count !== 0) $fatal(1, "jump trained direction");
        if (pred_next_pc !== (TAGGED ? B + 4 : TARGET)) $fatal(1, "jump target policy");
        lookup_pc = A;
        fall_through = A + 4;
        tick(0, 0, 0, A);
        training = evidence;
        tick(1, 1, 1, A);
        tick(0, 0, 0, A);
        if (evidence[H-1:0] !== 1) $fatal(1, "history shift");
        if (!TAGGED) begin
            update_bits_pht_count = 1;
            tick(1, 1, 1, A);
            repeat (3) tick(0, 0, 0, A);
            if (pred_count !== 0) $fatal(1, "trained with resolution history");
            repeat (H) tick(1, 1, 0, B);
            tick(0, 0, 0, A);
            if (pred_count !== 2 || pred_next_pc !== TARGET) $fatal(1, "saved GShare index");
        end else begin
            repeat (H) tick(1, 1, 0, B);
            tick(0, 0, 0, A);
            if (evidence[2] !== 1 || evidence[4] !== 0 || pred_next_pc !== TARGET)
                $fatal(1, "short bank did not override base");
            training = evidence;
            tick(1, 1, 0, A);
            repeat (1 + PIPE) tick(0, 0, 0, A);
            if (evidence[5:2] !== 4'b0101 || pred_next_pc !== A + 4) $fatal(1, "long bank allocation");
            tick(1, 1, 1, A);
            tick(1, 1, 0, B);
            tick(1, 1, 0, B);
            tick(0, 0, 0, A);
            if (evidence[5:2] !== 4'b0111 || pred_next_pc !== A + 4) $fatal(1, "longest matching history");
            training = evidence;
            repeat (2) tick(1, 1, 1, A);
            tick(1, 1, 0, A);
            repeat (H) tick(1, 1, 0, B);
            tick(0, 0, 0, A);
            if (evidence[5:4] !== 2'b11 || pred_next_pc !== TARGET) $fatal(1, "lost same-row update");
        end
        reset_n = 0;
        tick(0, 0, 0, A);
        reset_n = 1;
        tick(0, 0, 0, A);
        if (pred_next_pc !== A + 4 || evidence[H-1:0] !== 0 || pred_count !== 0) $fatal(1, "reset");
        $display("DIRECTION_ORDER PASS");
        $finish;
    end
endmodule
