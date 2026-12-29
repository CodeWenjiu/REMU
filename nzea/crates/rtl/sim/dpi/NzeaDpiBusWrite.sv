module NzeaDpiBusWrite(
  input  wire          clock,
  input  wire          enable,
  input  wire [@MSB@:0] addr,
  input  wire [@MSB@:0] wdata,
  input  wire [31:0]   wstrb
);
  import "DPI-C" context function void bus_write(
    input @WORD@ addr,
    input @WORD@ wdata,
    input int wstrb
  );

  always @(posedge clock) begin
    if (enable)
      bus_write(addr, wdata, wstrb);
  end
endmodule
