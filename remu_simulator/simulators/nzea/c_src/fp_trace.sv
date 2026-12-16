module RemuFpTrace(
    input clock, resetN, issue, commit, flush, fault,
    input [31:0] pc, inst,
    input valid, write, dirty,
    input [4:0] rd,
    input [31:0] data,
    input [7:0] fcsr,
    input [1:0] fs
);
    import "DPI-C" context function void remu_fp_trace(input int pc, inst, meta, data);

    // Isu tracks up to seven in-flight instructions. Only a retiring head is observable.
    logic [63:0] pending [0:7];
    logic [2:0] head, tail;
    logic report;
    logic [31:0] retired_pc, retired_inst, result;
    logic [15:0] fields;
    always @(posedge clock) begin
        report <= resetN && (commit || fault || valid);
        {retired_pc, retired_inst} <= fault ? {pc, inst} : pending[head];
        fields <= {fcsr, rd, dirty, write, valid};
        result <= data;
        if (!resetN || flush) begin
            head <= 0;
            tail <= 0;
        end else begin
            if (issue) begin
                pending[tail] <= {pc, inst};
                tail <= tail + 1'b1;
            end
            if (commit) head <= head + 1'b1;
        end
    end

    // The architectural FS update is visible after the retirement edge.
    always @(negedge clock)
        if (report && resetN)
            remu_fp_trace(retired_pc, retired_inst, {14'b0, fs, fields}, result);
endmodule

bind Middle RemuFpTrace remu_trace(
    .clock(clock), .resetN(resetN), .issue(moved_valid), .commit(commit_valid),
    .flush(flush_valid), .fault(fault), .pc(idis_pc), .inst(idis_fp_inst),
    .valid(fp_trace_valid), .write(fp_trace_bits_write), .dirty(fp_trace_bits_dirty),
    .rd(fp_trace_bits_rd), .data(fp_trace_bits_data), .fcsr(fp_trace_bits_fcsr),
    .fs(rf.csr.mstatus[14:13])
);
