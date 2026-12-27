module address_match(
    input [31:0] base, offset, predicted, fallthrough, rs1, rs2,
    input [7:0] op,
    output mismatch
);
    wire [31:0] address = base + offset;
    wire [31:0] next_pc;
    wire mispredict, mmio;
    Bru branch(.in_op(op), .in_base(base), .in_offset(offset), .in_rs1(rs1), .in_rs2(rs2),
               .in_predNextPc(predicted), .in_fallThrough(fallthrough),
               .in_fallMismatch(fallthrough != predicted), .in_jalrSum(rs1 + offset),
               .nextPc(next_pc), .mispredict(mispredict));
    MemPath memory(.path_issue_bits_src_0(base), .path_issue_bits_src_1(offset), .path_result_is_mmio(mmio));

    // Default RV32 device windows from PlatformDevices, including both blocks of the CLINT window.
    wire device = (address >= 32'h10000000 && address < 32'h10000008) ||
                  (address >= 32'h00100000 && address < 32'h00100004) ||
                  (address >= 32'h00200000 && address < 32'h00200020) ||
                  (address >= 32'h02000000 && address < 32'h0200c000);
    assign mismatch = (mmio != device) || (mispredict != (next_pc != predicted));
endmodule
