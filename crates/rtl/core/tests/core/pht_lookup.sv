module pht_lookup;
    reg clock = 0, reset_n = 0, valid = 0, taken = 0;
    reg [31:0] pc = 0, update_pc = 0, previous_pc;
    reg [1:0] count = 0;
    wire [2:0] prediction;
    Pht dut(clock, reset_n, pc, prediction[2], prediction[1:0], valid, update_pc, taken, count);
    always #5 clock = ~clock;

    reg [1:0] counters [0:63];
    reg [1:0] expected, write_count;
    reg [5:0] write_index;
    reg write_valid;
    always @(posedge clock) begin
        if (!reset_n) begin
            for (integer k = 0; k < 64; k++) counters[k] <= 0;
            expected <= 0;
            write_valid <= 0;
        end else begin
            expected <= counters[pc[7:2]];
            if (write_valid) counters[write_index] <= write_count;
            write_valid <= valid;
            write_index <= update_pc[7:2];
            write_count <= taken ? (count == 3 ? 3 : count + 1) : (count == 0 ? 0 : count - 1);
        end
    end

    initial begin
        repeat (2) @(negedge clock);
        for (integer i = 0; i < 4096; i++) begin
            reset_n = i % 257 != 256;
            previous_pc = update_pc;
            if (i % 7 != 0) update_pc = $urandom;
            case (i % 4)
                0: pc = previous_pc;
                1: pc = update_pc;
                2: pc = previous_pc ^ 32'h100;
                3: pc = $urandom;
            endcase
            valid = $urandom;
            taken = $urandom;
            count = $urandom;
            @(negedge clock);
            if (prediction !== {expected[1], expected})
                $fatal(1, "cycle %0d pc=%h prediction=%b expected count=%d", i, pc, prediction, expected);
        end
        $display("PHT_LOOKUP PASS cycles=4096");
        $finish;
    end
endmodule
