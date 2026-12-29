module tb;
    reg clock = 0, reset_n = 0;
    reg decoded_valid = 1, moved_ready = 1, operands = 0, permitted = 0;
    Middle dut(.clock(clock), .reset_n(reset_n), .decoded_valid(decoded_valid),
               .moved_ready(moved_ready), .redirect_valid(1'b0), .retire_valid(1'b0), .irq(32'b0));
    wire operand_en = dut.stat_core_middle_operand_wait.en;
    wire fp_en = dut.stat_core_middle_fp_wait.en;
    wire [63:0] operand_count = dut.stat_core_middle_operand_wait.value;
    wire [63:0] fp_count = dut.stat_core_middle_fp_wait.value;

    initial begin
        force dut.idisValid = decoded_valid;
        force dut.operandsReady = operands;
        force dut._fp_ready = permitted;
        $dumpfile("issue.vcd");
        $dumpvars(1, dut);
        #1 clock = 1;
        #1 clock = 0;
        reset_n = 1;
        for (integer i = 0; i < 16; i = i + 1) begin
            {decoded_valid, moved_ready, operands, permitted} = i[3:0];
            #1 clock = 1;
            #1 clock = 0;
            if (operand_en !== (i == 12 || i == 13) || fp_en !== (i == 14))
                $fatal(1, "wrong counter enable for inputs %04b", i[3:0]);
        end
        if (operand_count !== 2 || fp_count !== 1)
            $fatal(1, "unexpected wait totals");
        $finish;
    end
endmodule
