module tb;
    reg clock = 0, resetN = 0;
    reg decoded_valid = 1, moved_ready = 1, operands = 0, permitted = 0;
    Isu dut(.clock(clock), .resetN(resetN), .decoded_valid(decoded_valid),
            .moved_ready(moved_ready), .flush(1'b0), .commit(1'b0));

    initial begin
        force dut._read_ready = operands;
        force dut._fp_ready = permitted;
        $dumpfile("issue.vcd");
        $dumpvars(1, dut);
        #1 clock = 1;
        #1 clock = 0;
        resetN = 1;
        for (integer i = 0; i < 16; i = i + 1) begin
            {decoded_valid, moved_ready, operands, permitted} = i[3:0];
            #1 clock = 1;
            #1 clock = 0;
            if (dut.wait_0.en !== (i == 12 || i == 13) || dut.fpWait.en !== (i == 14))
                $fatal(1, "wrong counter enable for inputs %04b", i[3:0]);
        end
        if (dut.wait_0.value !== 2 || dut.fpWait.value !== 1)
            $fatal(1, "unexpected wait totals");
        $finish;
    end
endmodule
