use std::fmt::Write as _;

use nzea::Generator;
use rtl_core::{Core, CoreConfig, NzeaCore, Xlen, idu::Idu};

const BASE: u64 = 0x8000_0000;

fn config(has_f: bool) -> CoreConfig {
    CoreConfig {
        isa: rtl_core::Isa {
            has_m: true,
            has_f,
            ..rtl_core::Isa::i(Xlen::Rv32)
        },
        reset_pc: BASE,
        policy: rtl_core::CorePolicy::BASELINE,
    }
}

fn r_type(f7: u32, rs2: u32, rs1: u32, f3: u32, rd: u32, op: u32) -> u32 {
    (f7 << 25) | (rs2 << 20) | (rs1 << 15) | (f3 << 12) | (rd << 7) | op
}

fn i_type(imm: i32, rs1: u32, f3: u32, rd: u32, op: u32) -> u32 {
    let imm = (imm as u32) & 0xfff;
    (imm << 20) | (rs1 << 15) | (f3 << 12) | (rd << 7) | op
}

fn s_type(imm: i32, rs2: u32, rs1: u32, f3: u32, op: u32) -> u32 {
    let imm = imm as u32;
    (((imm >> 5) & 0x7f) << 25) | (rs2 << 20) | (rs1 << 15) | (f3 << 12) | ((imm & 0x1f) << 7) | op
}

fn u_type(imm20: u32, rd: u32, op: u32) -> u32 {
    ((imm20 & 0xf_ffff) << 12) | (rd << 7) | op
}

fn csr(csr: u32, rs1: u32, f3: u32, rd: u32) -> u32 {
    (csr << 20) | (rs1 << 15) | (f3 << 12) | (rd << 7) | 0x73
}

#[test]
fn decode_fp_instructions() {
    let cfg = config(true);
    let tb = IDU_TB;
    nzea_test::simulate(&Idu(cfg).elaborate(), Idu::NAME, tb);
}

#[test]
fn non_f_core_omits_fp_trace() {
    let cfg = config(false);
    let design = Core(cfg, &rtl_platform::mmio_ranges(false)).elaborate();
    assert!(design.verify());
    let dir = nzea_test::lower(&design, Core::NAME);
    let rtl = std::fs::read_to_string(dir.path().join("design.sv")).unwrap();
    let header = &rtl[rtl.find("module Core").unwrap()..];
    let header = &header[..header.find("\n);").unwrap()];
    assert!(!header.contains("fp_trace"), "{header}");
    assert!(!rtl.contains("FpIssue"));
}

#[test]
fn core_top_exposes_fp_trace() {
    let cfg = config(true);
    let design = NzeaCore(cfg).elaborate();
    assert!(design.verify());
    let dir = nzea_test::lower(&design, NzeaCore::NAME);
    let rtl = std::fs::read_to_string(dir.path().join("design.sv")).unwrap();
    let header = &rtl[rtl.find("module NzeaCore").unwrap()..];
    let header = &header[..header.find("\n);").unwrap()];
    for field in [
        "fp_trace_valid",
        "fp_trace_bits_write",
        "fp_trace_bits_rd",
        "fp_trace_bits_data",
        "fp_trace_bits_fcsr",
        "fp_trace_bits_dirty",
    ] {
        assert!(header.contains(field), "missing {field}:\n{header}");
    }
    assert!(rtl.contains("FpIssue"));
}

#[test]
fn core_executes_fp_and_reports_trace() {
    check_fp_trace(config(true));
}

#[test]
fn floating_point_and_traps_work_without_the_integer_multiplier() {
    for has_c in [false, true] {
        let mut cfg = config(true);
        cfg.isa.has_m = false;
        cfg.isa.has_c = has_c;
        check_fp_trace(cfg);
    }
}

#[test]
fn pipelined_fp_preserves_retirement_and_exceptions() {
    let mut cfg = config(true);
    cfg.policy.implementation.pipelined_fpu = true;
    check_fp_trace(cfg);
}

fn check_fp_trace(cfg: CoreConfig) {
    let design = Core(cfg, &rtl_platform::mmio_ranges(false)).elaborate();
    assert!(design.verify());
    let dir = nzea_test::lower(&design, Core::NAME);
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/fp/hardfloat.nu");
    let fp_sv = dir.path().join("FpIssue.sv");
    nzea_test::run(
        "nu",
        &["-n", script.to_str().unwrap(), fp_sv.to_str().unwrap()],
        dir.path(),
    );

    let (words, illegal_pc) = fp_program();
    let mut program = String::new();
    for (i, word) in words.iter().enumerate() {
        writeln!(
            program,
            "    mem[{i}*4+0]={}; mem[{i}*4+1]={}; mem[{i}*4+2]={}; mem[{i}*4+3]={};",
            *word & 0xff,
            (word >> 8) & 0xff,
            (word >> 16) & 0xff,
            (word >> 24) & 0xff,
        )
        .unwrap();
    }
    let tb = TB
        .replace("@PROGRAM@", program.trim_end())
        .replace("@ILLEGAL_PC@", &format!("32'h{illegal_pc:08x}"));
    std::fs::write(dir.path().join("tb.sv"), tb).unwrap();
    nzea_test::run(
        "iverilog",
        &[
            "-g2012",
            "-gstrict-expr-width",
            "-s",
            "tb",
            "-o",
            "sim.vvp",
            "design.sv",
            "FpIssue.sv",
            "tb.sv",
        ],
        dir.path(),
    );
    let out = nzea_test::run("vvp", &["sim.vvp"], dir.path());
    assert!(out.contains("FP PASS"), "missing pass marker:\n{out}");
}

fn fp_program() -> (Vec<u32>, u32) {
    let mut words = Vec::new();
    let push = |words: &mut Vec<u32>, word| words.push(word);

    push(&mut words, i_type(1, 0, 0, 4, 0x13));
    push(&mut words, u_type(2, 5, 0x37));
    push(&mut words, csr(0x300, 5, 2, 0));
    push(&mut words, r_type(0x68, 0, 4, 0, 1, 0x53));
    push(&mut words, r_type(0x00, 1, 1, 0, 2, 0x53));
    push(&mut words, u_type(0x80001, 6, 0x37));
    push(&mut words, i_type(-256, 6, 0, 6, 0x13));
    push(&mut words, s_type(0, 2, 6, 2, 0x27));
    push(&mut words, i_type(0, 6, 2, 3, 0x07));
    push(&mut words, r_type(0x70, 0, 3, 0, 7, 0x53));
    push(&mut words, r_type(0x50, 2, 3, 2, 8, 0x53));
    push(&mut words, csr(0x002, 1, 5, 0));
    push(&mut words, r_type(0x60, 0, 3, 0, 9, 0x53));
    push(&mut words, csr(0x300, 0, 2, 10));
    push(&mut words, u_type(0x80000, 5, 0x37));
    push(&mut words, i_type(0x100, 5, 0, 5, 0x13));
    push(&mut words, csr(0x305, 5, 1, 0));
    push(&mut words, u_type(6, 5, 0x37));
    push(&mut words, csr(0x300, 5, 3, 0));
    let illegal_pc = BASE + words.len() as u64 * 4;
    push(&mut words, r_type(0x00, 1, 1, 0, 5, 0x53));
    push(&mut words, i_type(0x77, 0, 0, 12, 0x13));
    push(&mut words, 0x0000_006f);
    while words.len() < 64 {
        push(&mut words, 0x0000_0013);
    }
    push(&mut words, i_type(0x55, 0, 0, 11, 0x13));
    push(&mut words, 0x0000_006f);
    (words, illegal_pc as u32)
}

const IDU_TB: &str = r#"
module tb;
  localparam integer W = 32;
  localparam integer P = 10;
  localparam integer OPW = 13;
  localparam integer SYS = 4 << P;
  reg [31:0] inst;
  wire [W-1:0] out_pc, out_next_pc, out_imm;
  wire [1:0] out_pht_count;
  wire [4:0] out_rd_index, out_rs1_index, out_rs2_index;
  wire [8:0] out_srcs;
  wire out_backend;
  wire [OPW-1:0] out_op;
  wire [2:0] out_csr_code;
  wire [4:0] out_fp_op;
  wire [31:0] out_fp_inst;
  Idu dut(.*);

  task automatic check(input [31:0] word, input [4:0] fp_op, input [12:0] op,
                       input mem, input [8:0] srcs, input [4:0] rd);
    begin
      inst = word;
      #1;
      if (out_fp_op !== fp_op || out_fp_inst !== word ||
          out_op !== op || out_backend !== mem || out_srcs !== srcs ||
          out_rd_index !== rd || out_rs1_index !== word[19:15] ||
          out_rs2_index !== word[24:20]) begin
        $display("word=%h fp_op=%0d op=%h mem=%b srcs=%h rd=%0d rs1=%0d rs2=%0d",
                 word, out_fp_op, out_op, out_backend, out_srcs, out_rd_index,
                 out_rs1_index, out_rs2_index);
        $fatal(1, "expected fp_op=%0d op=%h mem=%b srcs=%h rd=%0d",
               fp_op, op, mem, srcs, rd);
      end
    end
  endtask

  initial begin
    check(32'h003100d3, 4, 1, 0, 1, 0);
    check(32'h0040a007, 24, 4, 1, 4, 0);
    check(32'h0020a427, 25, 128, 1, 32, 0);
    check(32'ha020a2d3, 9, 1, 0, 1, 5);
    check(32'hd00280d3, 14, 1, 0, 1, 0);
    check(32'hf0028153, 23, 1, 0, 1, 0);
    check(32'h001022f3, 31, SYS + 1, 0, 128, 5);
    check(32'h00100093, 31, 1, 0, 4, 1);
    $display("BEHAVIOR_PASS fp decode");
    $finish;
  end
endmodule
"#;

const TB: &str = r#"`timescale 1ns/1ps
module tb;
  localparam integer MEM_BYTES = 65536;

  reg clock = 0;
  reg reset = 1;
  wire reset_n = !reset;
  reg [31:0] irq = 0;

  wire ibus_req_ready;
  wire ibus_req_valid;
  wire [31:0] ibus_req_bits_addr;
  wire [3:0] ibus_req_bits_user;
  wire ibus_req_bits_id;
  wire ibus_resp_ready;
  reg ibus_resp_valid = 0;
  reg [31:0] ibus_resp_bits_data = 0;
  reg [3:0] ibus_resp_bits_user = 0;
  reg ibus_resp_bits_id = 0;

  wire dbus_req_ready;
  wire dbus_req_valid;
  wire [31:0] dbus_req_bits_addr;
  wire [31:0] dbus_req_bits_wdata;
  wire dbus_req_bits_wen;
  wire [3:0] dbus_req_bits_wstrb;
  wire [5:0] dbus_req_bits_user;
  wire dbus_req_bits_id;
  wire dbus_resp_ready;
  reg dbus_resp_valid = 0;
  reg [31:0] dbus_resp_bits_data = 0;
  reg [5:0] dbus_resp_bits_user = 0;
  reg dbus_resp_bits_id = 0;

  wire commit_msg_valid;
  wire [31:0] commit_msg_bits_next_pc;
  wire [4:0] commit_msg_bits_rd_index;
  wire [31:0] commit_msg_bits_rd_value;
  wire commit_msg_bits_is_mmio;
  wire commit_msg_bits_csr_valid;
  wire [11:0] commit_msg_bits_csr_addr;
  wire [31:0] commit_msg_bits_csr_data;

  wire trap_report_valid;
  wire [31:0] trap_report_bits_mepc;
  wire [31:0] trap_report_bits_mcause;
  wire [31:0] trap_report_bits_mstatus;
  wire trap_report_bits_is_mret;

  wire fp_trace_valid;
  wire fp_trace_bits_write;
  wire [4:0] fp_trace_bits_rd;
  wire [31:0] fp_trace_bits_data;
  wire [7:0] fp_trace_bits_fcsr;
  wire fp_trace_bits_dirty;

  reg [7:0] mem [0:MEM_BYTES-1];
  integer cycle = 0;
  integer fp_seen = 0;
  integer fp_expected = 0;
  integer trap_seen = 0;
  integer marker_seen = 0;
  reg [7:0] exp_write [0:15];
  reg [7:0] exp_dirty [0:15];
  reg [4:0] exp_rd [0:15];
  reg [31:0] exp_data [0:15];
  reg [7:0] exp_fcsr [0:15];
  reg exp_check [0:15];

  Core dut(.*);

  always #5 clock = ~clock;

  function automatic [31:0] read_bus(input [31:0] addr);
    integer k;
    integer idx;
    begin
      idx = addr[15:0];
      read_bus = 32'b0;
      for (k = 0; k < 4; k = k + 1)
        read_bus[k*8 +: 8] = mem[idx + k];
    end
  endfunction

  task automatic expect_fp(input write, input dirty, input [4:0] rd,
                           input [31:0] data, input [7:0] fcsr, input check_data);
    begin
      exp_write[fp_expected] = write;
      exp_dirty[fp_expected] = dirty;
      exp_rd[fp_expected] = rd;
      exp_data[fp_expected] = data;
      exp_fcsr[fp_expected] = fcsr;
      exp_check[fp_expected] = check_data;
      fp_expected = fp_expected + 1;
    end
  endtask

  assign ibus_req_ready = reset_n && !ibus_resp_valid;
  assign dbus_req_ready = reset_n && !dbus_resp_valid;

  always @(posedge clock) begin
    if (!reset_n) begin
      ibus_resp_valid <= 0;
    end else begin
      if (ibus_resp_valid && ibus_resp_ready)
        ibus_resp_valid <= 0;
      if (ibus_req_valid && ibus_req_ready) begin
        ibus_resp_valid <= 1;
        ibus_resp_bits_data <= read_bus(ibus_req_bits_addr);
        ibus_resp_bits_user <= ibus_req_bits_user;
        ibus_resp_bits_id <= ibus_req_bits_id;
      end
    end
  end

  integer b;
  always @(posedge clock) begin
    if (!reset_n) begin
      dbus_resp_valid <= 0;
    end else begin
      if (dbus_resp_valid && dbus_resp_ready)
        dbus_resp_valid <= 0;
      if (dbus_req_valid && dbus_req_ready) begin
        if (dbus_req_bits_wen) begin
          for (b = 0; b < 4; b = b + 1)
            if (dbus_req_bits_wstrb[b])
              mem[dbus_req_bits_addr[15:0] + b] <= dbus_req_bits_wdata[b*8 +: 8];
          dbus_resp_bits_data <= 32'b0;
        end else begin
          dbus_resp_bits_data <= read_bus(dbus_req_bits_addr);
        end
        dbus_resp_valid <= 1;
        dbus_resp_bits_user <= dbus_req_bits_user;
        dbus_resp_bits_id <= dbus_req_bits_id;
      end
    end
  end

  always @(posedge clock) begin
    if (!reset_n) begin
      cycle <= 0;
    end else begin
      cycle <= cycle + 1;
      if (cycle > 3000)
        $fatal(1, "timeout fp=%0d/%0d traps=%0d marker=%0d",
               fp_seen, fp_expected, trap_seen, marker_seen);
      if (fp_trace_valid) begin
        if (fp_seen >= fp_expected)
          $fatal(1, "extra FP trace write=%b dirty=%b rd=%0d data=%h fcsr=%h",
                 fp_trace_bits_write, fp_trace_bits_dirty, fp_trace_bits_rd,
                 fp_trace_bits_data, fp_trace_bits_fcsr);
        if (!commit_msg_valid ||
            fp_trace_bits_write !== exp_write[fp_seen] ||
            fp_trace_bits_dirty !== exp_dirty[fp_seen] ||
            (exp_write[fp_seen] && fp_trace_bits_rd !== exp_rd[fp_seen]) ||
            fp_trace_bits_fcsr !== exp_fcsr[fp_seen] ||
            (exp_check[fp_seen] && fp_trace_bits_data !== exp_data[fp_seen]))
          $fatal(1, "FP event %0d: got w=%b d=%b rd=%0d data=%h fcsr=%h",
                 fp_seen, fp_trace_bits_write, fp_trace_bits_dirty,
                 fp_trace_bits_rd, fp_trace_bits_data, fp_trace_bits_fcsr);
        fp_seen = fp_seen + 1;
      end
      if (trap_report_valid) begin
        if (trap_report_bits_is_mret)
          $fatal(1, "unexpected mret");
        if (trap_report_bits_mcause !== 32'd2 ||
            trap_report_bits_mepc !== @ILLEGAL_PC@)
          $fatal(1, "bad trap cause=%h epc=%h",
                 trap_report_bits_mcause, trap_report_bits_mepc);
        if (commit_msg_valid || fp_trace_valid)
          $fatal(1, "fault retired");
        trap_seen = trap_seen + 1;
      end
      if (commit_msg_valid) begin
        if (commit_msg_bits_rd_index == 7 && commit_msg_bits_rd_value !== 32'h40000000)
          $fatal(1, "fmv.x.w got %h", commit_msg_bits_rd_value);
        if (commit_msg_bits_rd_index == 8 && commit_msg_bits_rd_value !== 32'd1)
          $fatal(1, "feq.s got %h", commit_msg_bits_rd_value);
        if (commit_msg_bits_rd_index == 9 && commit_msg_bits_rd_value !== 32'd2)
          $fatal(1, "fcvt.w.s got %h", commit_msg_bits_rd_value);
        if (commit_msg_bits_rd_index == 10 &&
            (commit_msg_bits_rd_value & 32'h80006000) !== 32'h80006000)
          $fatal(1, "mstatus dirty not set: %h", commit_msg_bits_rd_value);
        if (commit_msg_bits_rd_index == 11 && commit_msg_bits_rd_value === 32'h55)
          marker_seen = 1;
      end
      if (trap_seen == 1 && fp_seen == fp_expected && marker_seen == 1) begin
        $display("FP PASS events=%0d", fp_seen);
        $finish;
      end
    end
  end

  initial begin
@PROGRAM@
    expect_fp(1, 1, 1, 32'h3f800000, 8'h00, 1);
    expect_fp(1, 1, 2, 32'h40000000, 8'h00, 1);
    expect_fp(0, 0, 0, 32'h0, 8'h00, 0);
    expect_fp(1, 1, 3, 32'h40000000, 8'h00, 1);
    expect_fp(0, 0, 0, 32'h40000000, 8'h00, 1);
    expect_fp(0, 0, 0, 32'd1, 8'h00, 1);
    expect_fp(0, 1, 0, 32'h0, 8'h20, 1);
    expect_fp(0, 0, 0, 32'd2, 8'h20, 1);
    repeat (5) @(posedge clock);
    #1 reset = 0;
  end
endmodule
"#;
