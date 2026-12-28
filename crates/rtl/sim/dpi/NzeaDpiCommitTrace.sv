module NzeaDpiCommitTrace(
  input  wire          clock,
  input  wire          enable,
  input  wire [@MSB@:0] next_pc,
  input  wire          csr_valid,
  input  wire [31:0]   csr_addr,
  input  wire [@MSB@:0] csr_data,
  input  wire [31:0]   gpr_addr,
  input  wire [@MSB@:0] gpr_data,
  input  wire          is_mmio
);
  import "DPI-C" context function void commit_trace(
    input @WORD@ next_pc,
    input bit csr_valid,
    input int csr_addr,
    input @WORD@ csr_data,
    input int gpr_addr,
    input @WORD@ gpr_data,
    input bit is_mmio
  );

  always @(posedge clock) begin
    if (enable)
      commit_trace(next_pc, csr_valid, csr_addr, csr_data, gpr_addr, gpr_data, is_mmio);
  end
endmodule
