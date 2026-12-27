mod common;

use nzea::Generator;
use nzea_core::{Xlen, back::int::Sysu};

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
  reg [3:0] in_op;
  reg [2:0] in_csrType;
  reg [W-1:0] in_rs1, in_csrRdata, expected;
  wire [W-1:0] data;
  wire leaves, write, mret;
  Sysu dut(.*);
  integer i;
  initial begin
    in_csrRdata = {W/8{8'ha5}};
    for (i = 0; i < 256; i = i+1) begin
      {in_csrType, in_op} = i[6:0];
      in_rs1 = i[7] ? {W/8{8'h0f}} : 0;
      case (in_op)
        0, 3: expected = in_rs1;
        1, 4: expected = in_csrRdata | in_rs1;
        2, 5: expected = in_csrRdata & ~in_rs1;
        default: expected = 0;
      endcase
      #1;
      if (data !== expected || mret !== (in_op == 9) || leaves !== (in_csrType != 0) ||
          write !== (in_csrType != 0 && (i[7] || in_op == 0 || in_op == 3 || in_op > 5)))
        $fatal(1, "csr=%d op=%d rs1=%h", in_csrType, in_op, in_rs1);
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
