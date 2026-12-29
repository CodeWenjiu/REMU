module NzeaDpiI2cRead(
  input  wire          clock,
  input  wire          enable,
  input  wire [@MSB@:0] addr,
  output wire [@MSB@:0] rdata
);
  import "DPI-C" context function void bus_read(
    input  @WORD@ addr,
    output @WORD@ rdata
  );

  @WORD@ value;
  reg [@MSB@:0] registered;
  always @(posedge clock) begin
    if (enable) begin
      bus_read(addr, value);
      registered <= value;
    end
  end
  assign rdata = registered;
endmodule
