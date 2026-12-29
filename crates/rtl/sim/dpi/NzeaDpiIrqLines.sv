module NzeaDpiIrqLines(
  input  wire        clock,
  input  wire        enable,
  input  wire [31:0] bits
);
  import "DPI-C" context function void irq_lines(
    input int bits
  );

  always @(posedge clock) begin
    if (enable)
      irq_lines(bits);
  end
endmodule
