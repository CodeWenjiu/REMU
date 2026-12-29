module address_match(
    input [31:0] base, offset, predicted, fallthrough, rs1, rs2,
    input [7:0] op,
    output mismatch
);
    wire [31:0] address = base + offset;
    wire [31:0] next_pc;
    wire mispredict, mmio;
    Bru branch(.input_op(op), .input_base(base), .input_offset(offset), .input_rs1(rs1), .input_rs2(rs2),
               .input_predicted(predicted), .input_fall_through(fallthrough),
               .input_fall_mismatch(fallthrough != predicted), .input_jalr_sum(rs1 + offset),
               .next_pc(next_pc), .mispredict(mispredict));
    MemPath memory(.path_issue_bits_src_0(base), .path_issue_bits_src_1(offset), .path_result_is_mmio(mmio));

    // Default RV32 device windows from PlatformDevices, including both blocks of the CLINT window.
    wire device = (address >= 32'h10000000 && address < 32'h10000008) ||
                  (address >= 32'h00100000 && address < 32'h00100004) ||
                  (address >= 32'h00200000 && address < 32'h00200020) ||
                  (address >= 32'h02000000 && address < 32'h0200c000);
    assign mismatch = (mmio != device) || (mispredict != (next_pc != predicted));
endmodule
