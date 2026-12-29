module probe_tb;
    reg clock = 0, resetN = 0, kill = 0, request = 0, take = 0;
    reg [3:0] op;
    reg [2:0] rm;
    reg [31:0] a, b, c, expected;
    reg [4:0] expectedFlags;
    wire [31:0] result;
    wire [4:0] flags;
    wire ready, valid;
    integer vectors, fields, count = 0, delay;
    Fp32Probe dut(.request_op(op), .request_rm(rm), .request_a(a), .request_b(b), .request_c(c), .*);
    always #5 clock = ~clock;

    task automatic launch;
        begin
            if (ready !== 1 || valid !== 0) $fatal(1, "not idle at vector %0d", count);
            request = 1;
            @(negedge clock);
            request = 0;
            {op, rm, a, b, c} = 'x;
        end
    endtask

    task automatic cancel(input [3:0] operation, input integer age);
        begin
            op = operation;
            rm = 0;
            a = 32'h3f800000;
            b = 32'h40400000;
            c = 0;
            launch();
            repeat (age) @(negedge clock);
            kill = 1;
            @(negedge clock);
            kill = 0;
            repeat (32) begin
                @(negedge clock);
                if (valid !== 0) $fatal(1, "canceled op %0d escaped", operation);
            end
        end
    endtask

    initial begin
        repeat (3) @(negedge clock);
        resetN = 1;
        @(negedge clock);
        for (integer age = 0; age <= 6; age = age + 1) cancel(0, age);
        cancel(7, 5);
        cancel(8, 5);
        vectors = $fopen("vectors.txt", "r");
        if (!vectors) $fatal(1, "missing vectors");
        while (!$feof(vectors)) begin
            fields = $fscanf(vectors, "%h %h %h %h %h %h %h\n", op, rm, a, b, c, expected, expectedFlags);
            if (fields != 7) $fatal(1, "bad vector %0d", count);
            launch();
            delay = 0;
            while (valid !== 1 && delay < 32) begin
                if (ready !== 0) $fatal(1, "lost operation at vector %0d", count);
                @(negedge clock);
                delay = delay + 1;
            end
            if (count % 17 == 0) repeat (3) begin
                if (ready !== 0 || valid !== 1 || {result, flags} !== {expected, expectedFlags})
                    $fatal(1, "unstable result at vector %0d", count);
                @(negedge clock);
            end
            if (valid !== 1 || {result, flags} !== {expected, expectedFlags})
                $fatal(1, "vector %0d: got %h/%h expected %h/%h", count, result, flags, expected, expectedFlags);
            take = 1;
            @(negedge clock);
            take = 0;
            count = count + 1;
        end
        if (!count) $fatal(1, "empty input");
        $display("FP32 PASS vectors=%0d", count);
        $finish;
    end
endmodule
