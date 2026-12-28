module NzeaDpiTrapState(
  input  wire          clock,
  input  wire          enable,
  input  wire [@MSB@:0] mepc,
  input  wire [@MSB@:0] mcause,
  input  wire [@MSB@:0] mstatus,
  input  wire          is_mret
);
  import "DPI-C" context function void trap_state(
    input @WORD@ mepc,
    input @WORD@ mcause,
    input @WORD@ mstatus,
    input bit is_mret
  );

  always @(posedge clock) begin
    if (enable)
      trap_state(mepc, mcause, mstatus, is_mret);
  end
endmodule
