use nzea::Generator;
use rtl_core::{CoreConfig, Xlen, idu::Idu};

#[test]
fn decode_i_and_m() {
    for xlen in [Xlen::Rv32, Xlen::Rv64] {
        for has_m in [false, true] {
            let cfg = CoreConfig {
                isa: rtl_core::Isa {
                    has_m,
                    ..rtl_core::Isa::i(xlen)
                },
                reset_pc: 0x8000_0000,
                policy: rtl_core::CorePolicy::BASELINE,
            };
            let tb = TB
                .replace("XLEN_VALUE", &xlen.width().to_string())
                .replace("M_VALUE", if has_m { "1" } else { "0" });
            nzea_test::simulate(&Idu(cfg).elaborate(), Idu::NAME, &tb);
        }
    }
}

const TB: &str = r#"
module tb;
  localparam integer W = XLEN_VALUE, HAS_M = M_VALUE;
  localparam integer P = W == 64 ? 15 : 10;
  localparam integer OPW = P + (HAS_M ? 3 : 2);
  localparam integer BRU = 1 << P, MUL = 2 << P, DIV = 3 << P;
  localparam integer SYS = (HAS_M ? 4 : 2) << P;
  reg [31:0] inst;
  wire [W-1:0] out_pc, out_next_pc, out_imm;
  wire [1:0] out_pht_count;
  wire [4:0] out_rd_index, out_rs1_index, out_rs2_index;
  wire [8:0] out_srcs;
  wire out_backend;
  wire [OPW-1:0] out_op;
  wire [2:0] out_csr_code;
  Idu dut(.*);

  task automatic check(input [31:0] word, input [OPW-1:0] op, input [8:0] srcs,
                       input mem, input [4:0] rd, input [W-1:0] imm, input [2:0] csr);
    begin
      inst = word;
      #1;
      if ({out_pc, out_next_pc, out_pht_count} !== '0 ||
          out_rs1_index !== word[19:15] || out_rs2_index !== word[24:20] ||
          out_rd_index !== rd || out_imm !== imm || out_backend !== mem ||
          out_op !== op || out_srcs !== srcs || out_csr_code !== csr) begin
        $display("RV%0d M=%0d inst=%h pc=%h next=%h pht=%h rs1=%d rs2=%d",
                 W, HAS_M, word, out_pc, out_next_pc, out_pht_count, out_rs1_index, out_rs2_index);
        $display("got op=%h srcs=%h mem=%b rd=%d imm=%h csr=%d",
                 out_op, out_srcs, out_backend, out_rd_index, out_imm, out_csr_code);
        $fatal(1, "expected op=%h srcs=%h mem=%b rd=%d imm=%h csr=%d", op, srcs, mem, rd, imm, csr);
      end
    end
  endtask

  task automatic unknown(input [31:0] word);
    check(word, 0, 1, 0, 0, {{(W-12){word[31]}}, word[31:20]}, 0);
  endtask

  task automatic reg_op(input [31:0] word, input [OPW-1:0] op);
    check(word, op, 2, 0, 7, word[31:20], 0);
  endtask

  task automatic m_op(input [31:0] word, input [OPW-1:0] op);
    if (HAS_M && (W == 64 || word[6:0] == 7'h33)) reg_op(word, op);
    else unknown(word);
  endtask

  initial begin
    check(32'h89abc3b7, 1, 8, 0, 7, 64'hffffffff89abc000, 0);
    check(32'h12345397, 1, 16, 0, 7, 'h12345000, 0);
    check(32'h014ab3ef, BRU+2, 16, 0, 7, 'hab014, 0);
    check(32'h815ab3ef, BRU+2, 16, 0, 7, -64'h547ec, 0);
    check(32'hff9883e7, BRU+1, 4, 0, 7, -7, 0);
    check(32'h80b88163, BRU+4, 64, 0, 0, -4094, 0);
    check(32'h02b89be3, BRU+8, 64, 0, 0, 'h836, 0);
    check(32'h02b8cbe3, BRU+16, 64, 0, 0, 'h836, 0);
    check(32'h02b8dbe3, BRU+32, 64, 0, 0, 'h836, 0);
    check(32'h02b8ebe3, BRU+64, 64, 0, 0, 'h836, 0);
    check(32'hfab8fbe3, BRU+128, 64, 0, 0, -74, 0);

    check(32'hff988383, 1, 4, 1, 7, -7, 0);
    check(32'hff989383, 2, 4, 1, 7, -7, 0);
    check(32'hff98a383, 4, 4, 1, 7, -7, 0);
    check(32'hff98c383, 8, 4, 1, 7, -7, 0);
    check(32'hff98d383, 16, 4, 1, 7, -7, 0);
    check(32'hfab88ba3, 32, 32, 1, 0, -73, 0);
    check(32'hfab89ba3, 64, 32, 1, 0, -73, 0);
    check(32'h02b8aba3, 128, 32, 1, 0, 55, 0);

    check(32'h30088393, 1, 4, 0, 7, 'h300, 1);
    check(32'h8008a393, 256, 4, 0, 7, -2048, 0);
    check(32'hff98b393, 512, 4, 0, 7, -7, 0);
    check(32'hff98c393, 16, 4, 0, 7, -7, 0);
    check(32'hff98e393, 8, 4, 0, 7, -7, 0);
    check(32'hff98f393, 4, 4, 0, 7, -7, 0);
    check(32'h01f89393, 32, 4, 0, 7, 31, 0);
    check(32'h01f8d393, 64, 4, 0, 7, 31, 0);
    check(32'h41f8d393, 128, 4, 0, 7, 'h41f, 0);
    reg_op(32'h00b883b3, 1);
    reg_op(32'h40b883b3, 2);
    reg_op(32'h00b8f3b3, 4);
    reg_op(32'h00b8e3b3, 8);
    reg_op(32'h00b8c3b3, 16);
    reg_op(32'h00b893b3, 32);
    reg_op(32'h00b8d3b3, 64);
    reg_op(32'h40b8d3b3, 128);
    reg_op(32'h00b8a3b3, 256);
    reg_op(32'h00b8b3b3, 512);

    check(32'h300893f3, SYS, 128, 0, 7, 'h300, 1);
    check(32'h3058a3f3, SYS+1, 128, 0, 7, 'h305, 2);
    check(32'h3418b3f3, SYS+2, 128, 0, 7, 'h341, 3);
    check(32'h3428d3f3, SYS+3, 256, 0, 7, 17, 4);
    check(32'h3408e3f3, SYS+4, 256, 0, 7, 17, 5);
    check(32'h3048f3f3, SYS+5, 256, 0, 7, 17, 6);
    check(32'h344893f3, SYS, 128, 0, 7, 'h344, 7);
    check(32'hfff893f3, SYS, 128, 0, 7, -1, 0);
    check(32'hffffd3f3, SYS+3, 256, 0, 7, 31, 0);
    check(32'h00000073, SYS+6, 1, 0, 0, 0, 0);
    check(32'h00100073, SYS+7, 1, 0, 0, 1, 0);
    check(32'h0ff8838f, SYS+8, 1, 0, 0, 'hff, 0);
    check(32'h30200073, SYS+9, 1, 0, 0, 'h302, 0);

    if (W == 64) begin
      check(32'hff98b383, 256, 4, 1, 7, -7, 0);
      check(32'hff98e383, 1024, 4, 1, 7, -7, 0);
      check(32'hfab8bba3, 512, 32, 1, 0, -73, 0);
      check(32'h03f89393, 32, 4, 0, 7, 63, 0);
      check(32'h03f8d393, 64, 4, 0, 7, 63, 0);
      check(32'h43f8d393, 128, 4, 0, 7, 'h43f, 0);
      check(32'hff98839b, 1024, 4, 0, 7, -7, 0);
      check(32'h01f8939b, 4096, 4, 0, 7, 31, 0);
      check(32'h01f8d39b, 8192, 4, 0, 7, 31, 0);
      check(32'h41f8d39b, 16384, 4, 0, 7, 'h41f, 0);
      reg_op(32'h00b883bb, 1024);
      reg_op(32'h40b883bb, 2048);
      reg_op(32'h00b893bb, 4096);
      reg_op(32'h00b8d3bb, 8192);
      reg_op(32'h40b8d3bb, 16384);
    end else begin
      unknown(32'hff98b383);
      unknown(32'hff98e383);
      unknown(32'hfab8bba3);
      unknown(32'h03f89393);
      unknown(32'h03f8d393);
      unknown(32'h43f8d393);
      unknown(32'hff98839b);
      unknown(32'h00b883bb);
    end

    m_op(32'h02b883b3, MUL+1);
    m_op(32'h02b893b3, MUL+2);
    m_op(32'h02b8a3b3, MUL+4);
    m_op(32'h02b8b3b3, MUL+8);
    m_op(32'h02b8c3b3, DIV+1);
    m_op(32'h02b8d3b3, DIV+2);
    m_op(32'h02b8e3b3, DIV+4);
    m_op(32'h02b8f3b3, DIV+8);
    m_op(32'h02b883bb, MUL+16);
    m_op(32'h02b8c3bb, DIV+16);
    m_op(32'h02b8d3bb, DIV+32);
    m_op(32'h02b8e3bb, DIV+64);
    m_op(32'h02b8f3bb, DIV+128);

    unknown(32'hffffffff);
    unknown(32'h000000f3);
    unknown(32'h00108073);
    unknown(32'h302000f3);
    unknown(32'h0000100f);
    unknown(32'h00b8abe3);
    unknown(32'h00b893e7);
    unknown(32'h04089393);
    unknown(32'h03f8939b);
    unknown(32'h43f8d39b);
    unknown(32'h02b893bb);
    unknown(32'h40b8f3b3);
    $display("BEHAVIOR_PASS idu RV%0d M=%0d", W, HAS_M);
    $finish;
  end
endmodule
"#;
