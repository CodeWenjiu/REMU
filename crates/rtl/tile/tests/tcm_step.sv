`define RAM_MEM dut.ram.mem.mem_ext.Memory

module tcm_step #(parameter WORDS = 0, CACHED = 1);
    reg clock = 0, reset = 1;
    always #5 clock = !clock;
    NzeaTile dut(.clock(clock), .reset(reset), .time_reset(reset), .ram_clock(clock));
    integer mode, cycle = 0, start = -1, stops = 0, conflicts = 0, fetches = 0, loads = 0;
    integer delta, total = 0, shortest = 'h7fffffff, longest = 0;

    integer histogram [0:31];
    wire [31:0] ia = dut.xbar.ins_0_req_bits_addr;
    wire [31:0] da = dut.xbar.ins_1_req_bits_addr;
    wire instruction = dut.xbar.ins_0_req_valid && ia[31:15] == 17'h4000;
    wire data = dut.xbar.ins_1_req_valid && da[31:15] == 17'h4000;
    initial begin
        if (!$value$plusargs("mode=%d", mode)) $fatal(1, "missing mode");
        for (integer j = 0; j < 32; j++) histogram[j] = 0;
        $readmemh("tcm_step.hex", `RAM_MEM, 0, WORDS-1);
        `RAM_MEM[1024] = mode;
        repeat (5) @(negedge clock);
        reset = 0;
    end
    always @(posedge clock) if (!reset) begin
        cycle = cycle + 1;
        if (cycle > 18000) $fatal(1, "timeout mode=%0d stops=%0d", mode, stops);
        if (start >= 0) begin
            if (instruction && data) conflicts = conflicts + 1;
            if (instruction && dut.xbar.ins_0_req_ready) fetches = fetches + 1;
            if (dut.xbar.ins_1_req_valid && dut.xbar.ins_1_req_ready && !dut.xbar.ins_1_req_bits_wen &&
                da == (mode == 1 ? 'h20008000 : 'h20004000)) loads = loads + 1;
        end

        if (dut.bench_timer.bus_req_valid && dut.bench_timer.bus_req_ready && dut.bench_timer.bus_req_bits_wen) begin
            if (dut.bench_timer.bus_req_bits_addr == 'h200000) begin
                if (start >= 0) $fatal(1, "duplicate START");
                start = cycle;
            end else begin
                if (start < 0) $fatal(1, "unpaired STOP");
                delta = cycle - start;
                start = -1;
                $display("step %0d cycles %0d", stops, delta);
                if (stops > 0) begin
                    total = total + delta;
                    if (delta < shortest) shortest = delta;
                    if (delta > longest) longest = delta;
                    histogram[$clog2(delta + 1) - 1]++;
                end
                stops = stops + 1;
            end
        end
        if (dut.finisher.bus_req_valid && dut.finisher.bus_req_ready && dut.finisher.bus_req_bits_wen) begin
            if (dut.finisher.bus_req_bits_wdata !== 1 || stops != 9 || dut.bench_timer.steps !== 8 ||
                dut.bench_timer.minCycles !== shortest || dut.bench_timer.maxCycles !== longest ||
                dut.bench_timer.sum !== total || dut.bench_timer.last !== delta)
                $fatal(1, "bad step result mode=%0d stops=%0d", mode, stops);
            if (mode && (fetches < 99 || loads != 27)) $fatal(1, "local requests %0d/%0d", fetches, loads);
            if (!mode && (fetches || loads)) $fatal(1, "unexpected local traffic");
            if (mode == 2 && !CACHED && !conflicts) $fatal(1, "no ITCM contention");
            for (integer j = 0; j < 32; j++) if (histogram[j]) $display("bucket %0d count %0d", j, histogram[j]);
            $display("TCM PASS mode=%0d min=%0d max=%0d sum=%0d conflicts=%0d", mode, shortest, longest, total, conflicts);
            $finish;
        end
    end
endmodule
