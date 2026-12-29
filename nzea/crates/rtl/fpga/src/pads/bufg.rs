pub(super) const BUFG: &str = r#"module Bufg(
  input I,
  output O
);
  BUFG bufg (.I(I), .O(O));
endmodule
"#;

pub(super) const RESET_SYNC: &str = r#"module TopResetSync(
  input  clock,
         rawN,
  output syncN
);

  reg  stage0;
  wire _GEN = ~rawN;
  reg  stage1;
  always @(posedge clock or posedge _GEN) begin
    if (_GEN) begin
      stage0 <= 1'h0;
      stage1 <= 1'h0;
    end
    else begin
      stage0 <= 1'h1;
      stage1 <= stage0;
    end
  end // always @(posedge, posedge)
  `ifdef ENABLE_INITIAL_REG_
    `ifdef FIRRTL_BEFORE_INITIAL
      `FIRRTL_BEFORE_INITIAL
    `endif // FIRRTL_BEFORE_INITIAL
    initial begin
      if (_GEN) begin
        stage0 = 1'h0;
        stage1 = 1'h0;
      end
    end // initial
    `ifdef FIRRTL_AFTER_INITIAL
      `FIRRTL_AFTER_INITIAL
    `endif // FIRRTL_AFTER_INITIAL
  `endif // ENABLE_INITIAL_REG_
  assign syncN = stage1;
endmodule
"#;
