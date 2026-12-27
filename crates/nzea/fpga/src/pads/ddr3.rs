use std::fmt::Write as _;

pub(super) const DQ_WIDTH: usize = 16;
pub(super) const DQ_WORD_WIDTH: usize = 64;
pub(super) const DQS_WIDTH: usize = 2;
pub(super) const DQS_WORD_WIDTH: usize = 8;
pub(super) const DM_WIDTH: usize = 2;
pub(super) const TAP_WIDTH: usize = 5;
pub(super) const TAP_LANES: usize = 2;
pub(super) const TAP_BITS: usize = TAP_WIDTH * TAP_LANES;
pub(super) const DQ_GROUP: &str = "DDR3_DQ_35";

pub(super) fn dq_pads() -> String {
    let mut text = String::new();
    writeln!(
        text,
        "module Ddr3DqPads(
  inout [15:0] DQ,
  input [63:0] dqOut,
  input oe,
  input [9:0] tap,
  input clk400,
  input clk200Inv,
  input clk400Dqs,
  input clk200Dqs,
  input ringReset,
  output [63:0] dqIn
);"
    )
    .unwrap();
    writeln!(text).unwrap();
    writeln!(
        text,
        "  wire [15:0] dqPad;
  wire [15:0] dqDelayed;
  wire [15:0] dqDrivePad;
  wire [15:0] dqTristate;

  reg [9:0] delayTapReg;
  reg delayLoadReg;
  always @(posedge clk200Dqs) begin
    delayTapReg <= tap;
    delayLoadReg <= (delayTapReg != tap);
  end
  wire delayLoad = delayLoadReg;"
    )
    .unwrap();
    writeln!(text).unwrap();
    for lane in 0..DQ_WIDTH {
        text.push_str(&dq_lane(lane));
        text.push('\n');
        if lane + 1 != DQ_WIDTH {
            text.push('\n');
        }
    }
    writeln!(text).unwrap();
    text.push_str("endmodule\n");
    text
}

fn dq_lane(lane: usize) -> String {
    let tap_slice = if lane < DQ_WIDTH / 2 {
        "tap[4:0]"
    } else {
        "tap[9:5]"
    };
    format!(
        r#"  (* IODELAY_GROUP = "{DQ_GROUP}" *)
  IDELAYE2 #(
    .DELAY_SRC("IDATAIN"),
    .IDELAY_TYPE("VAR_LOAD"),
    .IDELAY_VALUE(0),
    .HIGH_PERFORMANCE_MODE("TRUE"),
    .SIGNAL_PATTERN("DATA")
  ) dqDelay{lane} (
    .IDATAIN(dqPad[{lane}]),
    .DATAOUT(dqDelayed[{lane}]),
    .DATAIN(1'b0),
    .C(clk200Dqs),
    .CE(1'b0),
    .INC(1'b0),
    .LD(delayLoad),
    .LDPIPEEN(1'b0),
    .CNTVALUEIN({tap_slice}),
    .CNTVALUEOUT(),
    .REGRST(1'b0),
    .CINVCTRL(1'b0)
  );
  ISERDESE2 #(
    .DATA_RATE("DDR"),
    .DATA_WIDTH(4),
    .INTERFACE_TYPE("MEMORY_DDR3"),
    .IOBDELAY("IFD"),
    .NUM_CE(2),
    .SERDES_MODE("MASTER"),
    .DYN_CLKDIV_INV_EN("FALSE"),
    .DYN_CLK_INV_EN("FALSE"),
    .IS_CLKB_INVERTED("1")
  ) dqCapture{lane} (
    .Q1(dqIn[{q1}]),
    .Q2(dqIn[{q2}]),
    .Q3(dqIn[{q3}]),
    .Q4(dqIn[{q4}]),
    .SHIFTIN1(1'b0),
    .SHIFTIN2(1'b0),
    .D(1'b0),
    .DDLY(dqDelayed[{lane}]),
    .CLK(clk400),
    .CLKB(clk400),
    .CLKDIV(1'b0),
    .CLKDIVP(clk200Inv),
    .OCLK(clk400Dqs),
    .OCLKB(1'b0),
    .BITSLIP(1'b0),
    .CE1(1'b1),
    .CE2(1'b1),
    .RST(1'b0),
    .DYNCLKDIVSEL(1'b0),
    .DYNCLKSEL(1'b0),
    .OFB(1'b0)
  );
  OSERDESE2 #(
    .DATA_RATE_OQ("DDR"),
    .DATA_RATE_TQ("DDR"),
    .DATA_WIDTH(4),
    .TRISTATE_WIDTH(4),
    .SERDES_MODE("MASTER")
  ) dqDrive{lane} (
    .OQ(dqDrivePad[{lane}]),
    .TQ(dqTristate[{lane}]),
    .CLK(clk400Dqs),
    .CLKDIV(clk200Dqs),
    .D1(dqOut[{d1}]),
    .D2(dqOut[{d2}]),
    .D3(dqOut[{d3}]),
    .D4(dqOut[{d4}]),
    .D5(1'b0),
    .D6(1'b0),
    .D7(1'b0),
    .D8(1'b0),
    .OCE(1'b1),
    .RST(ringReset),
    .SHIFTIN1(1'b0),
    .SHIFTIN2(1'b0),
    .T1(~oe),
    .T2(~oe),
    .T3(~oe),
    .T4(~oe),
    .TBYTEIN(1'b0),
    .TCE(1'b1)
  );
  IOBUF #(
    .DRIVE(8),
    .IBUF_LOW_PWR("FALSE"),
    .SLEW("FAST")
  ) dqBuf{lane} (
    .IO(DQ[{lane}]),
    .I(dqDrivePad[{lane}]),
    .O(dqPad[{lane}]),
    .T(dqTristate[{lane}])
  );"#,
        q1 = 4 * lane,
        q2 = 4 * lane + 1,
        q3 = 4 * lane + 2,
        q4 = 4 * lane + 3,
        d1 = 4 * lane,
        d2 = 4 * lane + 1,
        d3 = 4 * lane + 2,
        d4 = 4 * lane + 3,
    )
}

pub(super) fn dqs_pads() -> String {
    let mut text = String::new();
    writeln!(
        text,
        "module Ddr3DqsPads(
  inout [1:0] DQS_P,
  inout [1:0] DQS_N,
  input [7:0] dqsOut,
  input oe,
  input clk400,
  input clk200,
  input ringReset
);"
    )
    .unwrap();
    writeln!(text).unwrap();
    writeln!(
        text,
        "  wire [1:0] dqsDrivePad;
  wire [1:0] dqsTristate;"
    )
    .unwrap();
    writeln!(text).unwrap();
    for lane in 0..DQS_WIDTH {
        text.push_str(&dqs_lane(lane));
        text.push('\n');
        if lane + 1 != DQS_WIDTH {
            text.push('\n');
        }
    }
    writeln!(text).unwrap();
    text.push_str("endmodule\n");
    text
}

fn dqs_lane(lane: usize) -> String {
    format!(
        r#"  OSERDESE2 #(
    .DATA_RATE_OQ("DDR"),
    .DATA_RATE_TQ("DDR"),
    .DATA_WIDTH(4),
    .TRISTATE_WIDTH(4),
    .SERDES_MODE("MASTER")
  ) dqsDrive{lane} (
    .OQ(dqsDrivePad[{lane}]),
    .TQ(dqsTristate[{lane}]),
    .CLK(clk400),
    .CLKDIV(clk200),
    .D1(dqsOut[{d1}]),
    .D2(dqsOut[{d2}]),
    .D3(dqsOut[{d3}]),
    .D4(dqsOut[{d4}]),
    .D5(1'b0),
    .D6(1'b0),
    .D7(1'b0),
    .D8(1'b0),
    .OCE(1'b1),
    .RST(ringReset),
    .SHIFTIN1(1'b0),
    .SHIFTIN2(1'b0),
    .T1(~oe),
    .T2(~oe),
    .T3(~oe),
    .T4(~oe),
    .TBYTEIN(1'b0),
    .TCE(1'b1)
  );
  OBUFTDS #(
    .SLEW("FAST")
  ) dqsBuf{lane} (
    .I(dqsDrivePad[{lane}]),
    .O(DQS_P[{lane}]),
    .OB(DQS_N[{lane}]),
    .T(dqsTristate[{lane}])
  );"#,
        d1 = 4 * lane,
        d2 = 4 * lane + 1,
        d3 = 4 * lane + 2,
        d4 = 4 * lane + 3,
    )
}

pub(super) fn dm_pads() -> String {
    let mut text = String::new();
    writeln!(
        text,
        "module Ddr3DmPads(
  output [1:0] pad,
  input [7:0] levels,
  input clk400Dqs,
  input clk200Dqs,
  input ringReset
);"
    )
    .unwrap();
    writeln!(text).unwrap();
    writeln!(text, "  wire [1:0] dmDrivePad;").unwrap();
    writeln!(text).unwrap();
    for bit in 0..DM_WIDTH {
        text.push_str(&dm_pin(bit));
        text.push('\n');
        if bit + 1 != DM_WIDTH {
            text.push('\n');
        }
    }
    writeln!(text).unwrap();
    text.push_str("endmodule\n");
    text
}

fn dm_pin(bit: usize) -> String {
    format!(
        r#"  OSERDESE2 #(
    .DATA_RATE_OQ("DDR"),
    .DATA_RATE_TQ("DDR"),
    .DATA_WIDTH(4),
    .TRISTATE_WIDTH(1),
    .SERDES_MODE("MASTER")
  ) dmDrive{bit} (
    .OQ(dmDrivePad[{bit}]),
    .CLK(clk400Dqs),
    .CLKDIV(clk200Dqs),
    .D1(levels[{d1}]),
    .D2(levels[{d2}]),
    .D3(levels[{d3}]),
    .D4(levels[{d4}]),
    .D5(1'b0),
    .D6(1'b0),
    .D7(1'b0),
    .D8(1'b0),
    .OCE(1'b1),
    .RST(ringReset),
    .SHIFTIN1(1'b0),
    .SHIFTIN2(1'b0),
    .T1(1'b0),
    .T2(1'b0),
    .T3(1'b0),
    .T4(1'b0),
    .TBYTEIN(1'b0),
    .TCE(1'b0)
  );
  OBUF #(
    .SLEW("FAST")
  ) dmBuf{bit} (
    .I(dmDrivePad[{bit}]),
    .O(pad[{bit}])
  );"#,
        d1 = 4 * bit,
        d2 = 4 * bit + 1,
        d3 = 4 * bit + 2,
        d4 = 4 * bit + 3,
    )
}

pub(super) fn sdr_pads(width: usize) -> String {
    let mut text = String::new();
    writeln!(
        text,
        "module Ddr3SdrPads{width}(
  output [{}:0] pad,
  input [{}:0] levels,
  input clk400,
  input clk200,
  input ringReset
);",
        width - 1,
        2 * width - 1
    )
    .unwrap();
    writeln!(text).unwrap();
    for bit in 0..width {
        writeln!(text, "  wire padOq_{bit};").unwrap();
    }
    writeln!(text).unwrap();
    for bit in 0..width {
        text.push_str(&sdr_pin(bit));
        text.push('\n');
        if bit + 1 != width {
            text.push('\n');
        }
    }
    writeln!(text).unwrap();
    text.push_str("endmodule\n");
    text
}

fn sdr_pin(bit: usize) -> String {
    format!(
        r#"  OSERDESE2 #(
    .DATA_RATE_OQ("DDR"),
    .DATA_RATE_TQ("DDR"),
    .DATA_WIDTH(4),
    .TRISTATE_WIDTH(1),
    .SERDES_MODE("MASTER")
  ) padDrive{bit} (
    .OQ(padOq_{bit}),
    .CLK(clk400),
    .CLKDIV(clk200),
    .D1(levels[{d1}]),
    .D2(levels[{d1}]),
    .D3(levels[{d2}]),
    .D4(levels[{d2}]),
    .D5(1'b0),
    .D6(1'b0),
    .D7(1'b0),
    .D8(1'b0),
    .OCE(1'b1),
    .RST(ringReset),
    .SHIFTIN1(1'b0),
    .SHIFTIN2(1'b0),
    .T1(1'b0),
    .T2(1'b0),
    .T3(1'b0),
    .T4(1'b0),
    .TBYTEIN(1'b0),
    .TCE(1'b0)
  );
  OBUF #(
    .SLEW("FAST")
  ) padBuf{bit} (
    .I(padOq_{bit}),
    .O(pad[{bit}])
  );"#,
        d1 = 2 * bit,
        d2 = 2 * bit + 1,
    )
}

pub(super) fn level_pads() -> String {
    r#"module Ddr3LevelPads(
  output pad,
  input level,
  input clk400
);

  wire padDrive;
  ODDR #(
    .DDR_CLK_EDGE("SAME_EDGE"),
    .INIT(1'b0),
    .SRTYPE("SYNC")
  ) levelDrive (
    .Q(padDrive),
    .C(clk400),
    .CE(1'b1),
    .D1(level),
    .D2(level),
    .R(1'b0),
    .S(1'b0)
  );
  OBUF #(
    .SLEW("FAST")
  ) levelBuf (
    .I(padDrive),
    .O(pad)
  );
endmodule
"#
    .to_string()
}

pub(super) fn ck_pads() -> String {
    r#"module Ddr3CkPads(
  output CK_P,
  output CK_N,
  input clk400Dqs
);

  wire ckPad;
  ODDR #(
    .DDR_CLK_EDGE("SAME_EDGE"),
    .INIT(1'b0),
    .SRTYPE("SYNC")
  ) ckDrive (
    .Q(ckPad),
    .C(clk400Dqs),
    .CE(1'b1),
    .D1(1'b1),
    .D2(1'b0),
    .R(1'b0),
    .S(1'b0)
  );
  OBUFDS #(
    .SLEW("FAST")
  ) ckBuf (
    .I(ckPad),
    .O(CK_P),
    .OB(CK_N)
  );
endmodule
"#
    .to_string()
}

pub(super) fn idelay_ctrl() -> String {
    format!(
        r#"module Ddr3IdelayCtrl(
  output READY,
  input refClk,
  input reset
);

  (* IODELAY_GROUP = "{DQ_GROUP}" *)
  IDELAYCTRL ctrl (
    .RDY(READY),
    .REFCLK(refClk),
    .RST(reset)
  );
endmodule
"#
    )
}
