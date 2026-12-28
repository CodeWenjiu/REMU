module ras_order #(parameter XLEN = 32, DEPTH = 8);
    localparam [2:0] PUSH = 3'b001, POP = 3'b010, CLEAR = 3'b100;
    reg clock = 0, reset_n = 0, clear, push, pop;
    reg [XLEN-1:0] link = 0;
    wire valid;
    wire [XLEN-1:0] target;
    reg [XLEN-1:0] stack [0:DEPTH-1];
    integer count;

    always #5 clock = ~clock;
    Ras dut (.*);

    task automatic tick(input [2:0] op);
        integer i;
        begin
            {clear, pop, push} = op;
            link = link + 64'h9e37_79b9_7f4a_7c14;
            @(posedge clock);
            if (!reset_n || clear) count = 0;
            else begin
                if (pop && count > 0) count = count - 1;
                if (push) begin
                    if (count == DEPTH) begin
                        for (i = 1; i < DEPTH; i = i + 1) stack[i-1] = stack[i];
                        count = count - 1;
                    end
                    stack[count] = link;
                    count = count + 1;
                end
            end
            @(negedge clock);
            if (valid !== (count > 0))
                $fatal(1, "at %0t count=%0d got valid=%b", $time, count, valid);
            if (count > 0 && target !== stack[count-1])
                $fatal(1, "at %0t expected target=%h got %h", $time, stack[count-1], target);
        end
    endtask

    initial begin
        tick(0);
        reset_n = 1;
        tick(POP);
        tick(POP | PUSH);
        tick(0);
        tick(POP | PUSH);
        tick(POP);

        repeat (3 * DEPTH + 1) tick(PUSH);
        repeat (DEPTH + 1) tick(POP);

        repeat (DEPTH) tick(PUSH);
        tick(POP | PUSH);
        repeat (DEPTH) tick(POP);

        repeat (DEPTH) tick(PUSH);
        tick(CLEAR | POP | PUSH);
        tick(POP);
        tick(PUSH);
        tick(CLEAR | PUSH);
        tick(PUSH);
        reset_n = 0;
        tick(PUSH);
        reset_n = 1;
        tick(0);
        tick(PUSH);
        tick(POP);
        $display("RAS_ORDER PASS");
        $finish;
    end
endmodule
