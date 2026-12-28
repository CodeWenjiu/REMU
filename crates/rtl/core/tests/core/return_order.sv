module return_order #(parameter XLEN = 32);
    reg clock = 0, reset_n = 0, ras_clear = 0;
    reg [XLEN-1:0] lookup_pc, fall_through, update_bits_pc, update_bits_ras_link;
    reg [XLEN-1:0] update_bits_target = 'h600;
    reg update_valid, update_bits_ras_push, update_bits_ras_pop, update_bits_taken = 1;
    reg [1:0] update_bits_pht_count = 0;
    wire [1:0] pred_count;
    wire [XLEN-1:0] pred_next_pc;
    localparam [XLEN-1:0] HOT = 'h100, CALL = 'h104, RET = 'h110, LINK = 'h800;
    localparam [XLEN-1:0] PAGE = RET + 'h1000, HIGH = RET | (1 << (XLEN - 1));

    always #5 clock = ~clock;
    Bpu dut (.*);

    task automatic tick(input [XLEN-1:0] lookup, writer, input pop, input [XLEN-1:0] link, expected);
        begin
            lookup_pc = lookup;
            fall_through = lookup + 4;
            update_valid = writer != 0;
            update_bits_pc = writer;
            update_bits_ras_pop = pop;
            update_bits_ras_push = link != 0;
            update_bits_ras_link = link;
            @(negedge clock);
            if (pred_next_pc !== expected)
                $fatal(1, "at %0t lookup=%h expected=%h predicted=%h", $time, lookup, expected, pred_next_pc);
        end
    endtask

    initial begin
        tick(HOT, 0, 0, 0, HOT + 4);
        reset_n = 1;
        update_bits_pht_count = 2;
        repeat (2) tick(HOT, HOT, 0, 0, HOT + 4);
        update_bits_pht_count = 0;
        tick(RET, RET, 1, 0, RET + 4);
        tick(HOT, CALL, 0, LINK, 'h600);
        tick(RET, 0, 0, 0, LINK);
        tick(HIGH, 0, 0, 0, HIGH + 4);
        tick(PAGE, PAGE, 1, LINK, PAGE + 4);
        tick(PAGE, 0, 0, 0, LINK);
        tick(RET, HIGH, 1, LINK + 4, LINK + 4);
        tick(RET, 0, 0, 0, RET + 4);
        tick(HIGH, 0, 0, 0, LINK + 4);
        ras_clear = 1;
        tick(HIGH, 0, 0, 0, HIGH + 4);
        ras_clear = 0;
        tick(HIGH, CALL, 0, LINK, LINK);
        reset_n = 0;
        tick(HIGH, HIGH, 1, 0, HIGH + 4);
        reset_n = 1;
        tick(HIGH, CALL, 0, LINK, HIGH + 4);
        tick(PAGE, 0, 0, 0, PAGE + 4);
        update_bits_pht_count = 2;
        tick(RET, RET, 1, 0, RET + 4);
        tick(RET, 0, 0, 0, RET + 4);
        tick(RET, 0, 0, 0, 'h600);
        tick(RET, CALL, 0, LINK, LINK);
        ras_clear = 1;
        tick(RET, 0, 0, 0, 'h600);
        $display("RETURN_ORDER PASS");
        $finish;
    end
endmodule
