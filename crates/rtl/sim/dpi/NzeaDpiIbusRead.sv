module NzeaDpiIbusRead(
  input  wire        enable,
  input  wire [@MSB@:0] addr,
  output wire [@MSB@:0] rdata
);
  import "DPI-C" context function void bus_read(
    input  @WORD@ addr,
    output @WORD@ rdata
  );

  @WORD@ value;
  always @(*) begin
    if (enable)
      bus_read(addr, value);
    else
      value = 'x;
  end
  assign rdata = value;
endmodule
