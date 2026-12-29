remu_macro::mod_prv!(common);

use nzea::Generator;
use rtl_core::{Xlen, back::int::Sysu};

#[test]
#[ignore = "requires NZEA_CARRY_REFERENCE; see README.md"]
fn equivalent_to_reference_carry() {
    common::check(Sysu);
}

#[test]
fn csr_post_state_and_write_enable() {
    for xlen in [Xlen::Rv32, Xlen::Rv64] {
        let tb = r#"
module tb;
  localparam W = XLEN_VALUE;
  reg [3:0] input_op;
  reg [2:0] input_csr_type;
  reg [W-1:0] input_rs1, input_old, expected;
  wire [W-1:0] data;
  wire leaves, write, mret;
  Sysu dut(.*);
  integer i;
  initial begin
    input_old = {W/8{8'ha5}};
    for (i = 0; i < 256; i = i+1) begin
      {input_csr_type, input_op} = i[6:0];
      input_rs1 = i[7] ? {W/8{8'h0f}} : 0;
      case (input_op)
        0, 3: expected = input_rs1;
        1, 4: expected = input_old | input_rs1;
        2, 5: expected = input_old & ~input_rs1;
        default: expected = 0;
      endcase
      #1;
      if (data !== expected || mret !== (input_op == 9) || leaves !== (input_csr_type != 0) ||
          write !== (input_csr_type != 0 && (i[7] || input_op == 0 || input_op == 3 || input_op > 5)))
        $fatal(1, "csr=%d op=%d rs1=%h", input_csr_type, input_op, input_rs1);
    end
    $display("BEHAVIOR_PASS sysu");
    $finish;
  end
endmodule
"#
        .replace("XLEN_VALUE", &xlen.width().to_string());
        nzea_test::simulate(&Sysu(xlen).elaborate(), Sysu::NAME, &tb);
    }
}
