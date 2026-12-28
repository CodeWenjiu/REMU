use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nzea_test::{TempDir, run};

const LAB: &str = env!("CARGO_BIN_EXE_rtl_lab");

fn lab(tmp: &TempDir, args: &[&str]) -> String {
    run(LAB, args, tmp.path())
}

fn fail(tmp: &TempDir, args: &[&str], expected: &str) {
    let output = Command::new(LAB)
        .args(args)
        .current_dir(tmp.path())
        .output()
        .unwrap();
    assert!(!output.status.success(), "accepted {args:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(expected),
        "missing {expected:?} in stderr:\n{stderr}"
    );
}

fn expected_ports(ports: &[(&str, &str, u32)]) -> String {
    ports
        .iter()
        .map(|&(name, dir, width)| format!("  {:<12} {:<4} {:>4}\n", name, dir, width))
        .collect::<Vec<String>>()
        .join("")
}

fn ports_after(out: &str) -> &str {
    out.split_once("ports:\n")
        .unwrap_or_else(|| panic!("missing ports section:\n{out}"))
        .1
}

fn simulate(dir: &Path, tb: &str, pass: &str) {
    let tb_path = dir.join("tb.v");
    fs::write(&tb_path, tb).unwrap();
    let mut sources: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("sv"))
        .collect();
    sources.sort();
    sources.push(tb_path);
    let vvp = dir.join("tb.vvp");
    let mut command = Command::new("iverilog");
    command.arg("-o").arg(&vvp);
    for source in &sources {
        command.arg(source);
    }
    let output = command
        .output()
        .unwrap_or_else(|error| panic!("iverilog is required in PATH: {error}"));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "iverilog failed:\n{stdout}\n{stderr}"
    );
    let output = Command::new("vvp")
        .arg(&vvp)
        .output()
        .unwrap_or_else(|error| panic!("vvp is required in PATH: {error}"));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "vvp failed:\n{stdout}\n{stderr}");
    assert!(stdout.contains(pass), "missing {pass}:\n{stdout}\n{stderr}");
}

#[test]
fn list_and_describe_match_the_generator_catalog() {
    let tmp = TempDir::new("lab_cli");
    let listed = lab(&tmp, &["list"]);
    let expected: String = [
        ("alu", "8-operation combinational ALU (course interface)"),
        (
            "reg_file",
            "32x32 register file, 2R1W, x0 hardwired (course interface)",
        ),
        (
            "shifter",
            "left / logical-right / arithmetic-right shifter (course interface)",
        ),
        ("simple_cpu", "single-cycle RV32I (course interface)"),
    ]
    .iter()
    .map(|&(name, doc)| format!("{:<12} {}\n", name, doc))
    .collect::<Vec<String>>()
    .join("");
    assert_eq!(listed, expected);

    let alu = lab(&tmp, &["describe", "alu", "--dataWidth", "32"]);
    assert!(alu.starts_with(
        "alu — 8-operation combinational ALU (course interface)\nparams:\n  dataWidth    Int    \n"
    ));
    assert!(!alu.contains("submodules:"));
    assert_eq!(
        ports_after(&alu),
        expected_ports(&[
            ("A", "In", 32),
            ("B", "In", 32),
            ("ALUop", "In", 3),
            ("Overflow", "Out", 1),
            ("CarryOut", "Out", 1),
            ("Zero", "Out", 1),
            ("Result", "Out", 32),
        ])
    );

    let missing = lab(&tmp, &["describe", "reg_file"]);
    assert!(missing.contains("give dataWidth, addrWidth to see the ports"));
    assert!(!missing.contains("ports:"));

    let cpu = lab(&tmp, &["describe", "simple_cpu", "--dataWidth", "32"]);
    assert!(cpu.contains("submodules: alu, reg_file, shifter\n"));
    assert_eq!(
        ports_after(&cpu),
        expected_ports(&[
            ("clk", "In", 1),
            ("rst", "In", 1),
            ("PC", "Out", 32),
            ("Instruction", "In", 32),
            ("Address", "Out", 32),
            ("MemWrite", "Out", 1),
            ("Write_data", "Out", 32),
            ("Write_strb", "Out", 4),
            ("Read_data", "In", 32),
            ("MemRead", "Out", 1),
        ])
    );

    fail(
        &tmp,
        &["describe", "missing"],
        "error: unknown generator 'missing'; known: alu, reg_file, shifter, simple_cpu",
    );
}

#[test]
fn rejects_invalid_arguments_and_parameter_values() {
    let tmp = TempDir::new("lab_args");
    fail(
        &tmp,
        &["gen", "alu", "--out", "out"],
        "error: missing dataWidth (try 'lab describe alu')",
    );
    fail(
        &tmp,
        &["gen", "alu", "--dataWidth"],
        "error: parameter 'dataWidth' needs a value",
    );
    fail(
        &tmp,
        &["gen", "alu", "--dataWidth", "--out"],
        "error: expected '--name value', got '--dataWidth'",
    );
    fail(
        &tmp,
        &["gen", "alu", "--out", "out", "--dataWidth", "1"],
        "error: dataWidth must be >= 2, got 1",
    );
    for width in ["-2147483648", "-2", "0", "1", "6"] {
        fail(
            &tmp,
            &["gen", "shifter", "--out", "out", "--dataWidth", width],
            &format!("error: dataWidth must be a power of two >= 2, got {width}"),
        );
    }
    fail(
        &tmp,
        &["gen", "simple_cpu", "--out", "out", "--dataWidth", "64"],
        "error: the course's simple_cpu is RV32I, got dataWidth 64",
    );
    fail(
        &tmp,
        &[
            "gen",
            "reg_file",
            "--out",
            "out",
            "--dataWidth",
            "32",
            "--addrWidth",
            "17",
        ],
        "error: addrWidth must be in 1..16, got 17",
    );

    let usage = lab(&tmp, &["unknown"]);
    assert!(usage.starts_with("usage:\n"));
    assert!(usage.contains("lab export <name> --dest <dir> [--param value ...]"));

    let described = lab(
        &tmp,
        &["describe", "alu", "--dataWidth", "32", "--extra", "ignored"],
    );
    assert_eq!(
        ports_after(&described),
        expected_ports(&[
            ("A", "In", 32),
            ("B", "In", 32),
            ("ALUop", "In", 3),
            ("Overflow", "Out", 1),
            ("CarryOut", "Out", 1),
            ("Zero", "Out", 1),
            ("Result", "Out", 32),
        ])
    );
}

#[test]
fn alu_generator_matches_the_reference_behavior() {
    let tmp = TempDir::new("lab_alu");
    let out = lab(&tmp, &["gen", "alu", "--out", "alu", "--dataWidth", "32"]);
    assert!(out.starts_with("generated alu -> "), "{out}");
    let dir = tmp.path().join("alu");
    let list = fs::read_to_string(dir.join("filelist.f")).unwrap();
    assert!(list.lines().any(|line| line == "alu.sv"), "{list}");
    simulate(&dir, ALU_TB, "ALU: PASS");
}

#[test]
fn reg_file_generator_is_two_read_one_write_with_hardwired_x0() {
    let tmp = TempDir::new("lab_reg_file");
    let described = lab(
        &tmp,
        &[
            "describe",
            "reg_file",
            "--dataWidth",
            "32",
            "--addrWidth",
            "5",
        ],
    );
    assert_eq!(
        ports_after(&described),
        expected_ports(&[
            ("clk", "In", 1),
            ("waddr", "In", 5),
            ("raddr1", "In", 5),
            ("raddr2", "In", 5),
            ("wen", "In", 1),
            ("wdata", "In", 32),
            ("rdata1", "Out", 32),
            ("rdata2", "Out", 32),
        ])
    );

    let out = lab(
        &tmp,
        &[
            "gen",
            "reg_file",
            "--out",
            "reg_file",
            "--dataWidth",
            "32",
            "--addrWidth",
            "5",
        ],
    );
    assert!(out.starts_with("generated reg_file -> "), "{out}");
    let dir = tmp.path().join("reg_file");
    assert!(dir.join("reg_file.sv").is_file());
    simulate(&dir, REG_FILE_TB, "REG_FILE: PASS");
}

#[test]
fn shifter_generator_handles_every_operation_and_amount() {
    let tmp = TempDir::new("lab_shifter");
    let described = lab(&tmp, &["describe", "shifter", "--dataWidth", "32"]);
    assert_eq!(
        ports_after(&described),
        expected_ports(&[
            ("A", "In", 32),
            ("B", "In", 5),
            ("Shiftop", "In", 2),
            ("Result", "Out", 32),
        ])
    );

    let out = lab(
        &tmp,
        &["gen", "shifter", "--out", "shifter", "--dataWidth", "32"],
    );
    assert!(out.starts_with("generated shifter -> "), "{out}");
    let dir = tmp.path().join("shifter");
    assert!(dir.join("shifter.sv").is_file());
    simulate(&dir, SHIFTER_TB, "SHIFTER: PASS");
}

#[test]
fn simple_cpu_uses_blackboxes_and_runs_a_program() {
    let tmp = TempDir::new("lab_cpu");
    let dir = tmp.path().join("cpu");
    let out = lab(
        &tmp,
        &["gen", "simple_cpu", "--out", "cpu", "--dataWidth", "32"],
    );
    assert!(out.starts_with("generated simple_cpu -> "), "{out}");

    let rtl = fs::read_to_string(dir.join("simple_cpu.sv")).unwrap();
    assert!(rtl.contains("module simple_cpu("), "{rtl}");
    assert!(rtl.contains("RF_wen"), "{rtl}");
    assert!(rtl.contains("RF_waddr"), "{rtl}");
    assert!(rtl.contains("RF_wdata"), "{rtl}");
    let list = fs::read_to_string(dir.join("filelist.f")).unwrap();
    assert!(list.lines().any(|line| line == "simple_cpu.sv"), "{list}");
    assert!(!list.contains("alu.sv"), "{list}");
    assert!(!list.contains("reg_file.sv"), "{list}");
    assert!(!list.contains("shifter.sv"), "{list}");
    assert!(!dir.join("alu.sv").exists());
    assert!(!dir.join("reg_file.sv").exists());
    assert!(!dir.join("shifter.sv").exists());

    lab(&tmp, &["gen", "alu", "--out", "cpu", "--dataWidth", "32"]);
    lab(
        &tmp,
        &[
            "gen",
            "reg_file",
            "--out",
            "cpu",
            "--dataWidth",
            "32",
            "--addrWidth",
            "5",
        ],
    );
    lab(
        &tmp,
        &["gen", "shifter", "--out", "cpu", "--dataWidth", "32"],
    );
    simulate(&dir, CPU_TB, "CPU: PASS");
}

#[test]
fn export_writes_plain_verilog_and_default_directories() {
    let tmp = TempDir::new("lab_export");
    let out = lab(
        &tmp,
        &["export", "alu", "--dest", "exported", "--dataWidth", "32"],
    );
    let dest = tmp.path().join("exported");
    assert!(out.starts_with("exported alu -> "), "{out}");
    assert!(out.lines().any(|line| line == "  alu.v"), "{out}");
    assert!(dest.join("alu.v").is_file());
    assert!(!dest.join("alu.sv").exists());
    assert!(!dest.join("filelist.f").exists());
    assert!(
        fs::read_to_string(dest.join("alu.v"))
            .unwrap()
            .contains("module alu(")
    );

    let generated = lab(&tmp, &["gen", "shifter", "--dataWidth", "32"]);
    assert!(
        generated.starts_with("generated shifter -> "),
        "{generated}"
    );
    assert!(tmp.path().join("build/lab/shifter/shifter.sv").is_file());
    let exported = lab(&tmp, &["export", "shifter", "--dataWidth", "32"]);
    assert!(exported.starts_with("exported shifter -> "), "{exported}");
    assert!(tmp.path().join("build/lab/shifter/shifter.v").is_file());
}

const ALU_TB: &str = r#"`timescale 1ns/1ns
module alu_lab_test;
  reg [31:0] A, B;
  reg [2:0] op;
  wire [31:0] R;
  wire O, C, Z;

  alu dut(.A(A), .B(B), .ALUop(op), .Overflow(O), .CarryOut(C), .Zero(Z), .Result(R));

  function [31:0] value(input [2:0] o, input [31:0] a, input [31:0] b);
    case (o)
      3'b000: value = a & b;
      3'b001: value = a | b;
      3'b010: value = a + b;
      3'b011: value = (a < b) ? 32'd1 : 32'd0;
      3'b100: value = a ^ b;
      3'b101: value = ~(a | b);
      3'b110: value = a - b;
      3'b111: value = ($signed(a) < $signed(b)) ? 32'd1 : 32'd0;
      default: value = 32'hxxxxxxxx;
    endcase
  endfunction

  function carry(input [2:0] o, input [31:0] a, input [31:0] b);
    reg [32:0] sum;
    begin
      sum = {1'b0, a} + {1'b0, b};
      case (o)
        3'b010: carry = sum[32];
        3'b110: carry = (a < b);
        default: carry = 1'b0;
      endcase
    end
  endfunction

  function overflow(input [2:0] o, input [31:0] a, input [31:0] b, input [31:0] r);
    case (o)
      3'b010: overflow = (a[31] == b[31]) && (r[31] != a[31]);
      3'b110: overflow = (a[31] != b[31]) && (r[31] != a[31]);
      default: overflow = 1'b0;
    endcase
  endfunction

  integer i, o;
  reg [31:0] expected;
  initial begin
    for (o = 0; o < 8; o = o + 1) begin
      op = o[2:0];
      for (i = 0; i < 5000; i = i + 1) begin
        A = $random;
        B = $random;
        #1;
        expected = value(op, A, B);
        if (R !== expected || Z !== (expected === 32'd0) ||
            C !== carry(op, A, B) || O !== overflow(op, A, B, expected)) begin
          $display("ERROR op=%b A=%h B=%h R=%h expected=%h Z=%b C=%b/%b O=%b/%b",
                   op, A, B, R, expected, Z, C, carry(op, A, B), O, overflow(op, A, B, expected));
          $finish;
        end
      end
    end
    $display("ALU: PASS");
    $finish;
  end
endmodule
"#;

const REG_FILE_TB: &str = r#"`timescale 1ns/1ns
module reg_file_lab_test;
  reg clk = 0;
  always #1 clk = ~clk;

  reg [4:0] waddr, raddr1, raddr2;
  reg wen;
  reg [31:0] wdata;
  wire [31:0] rdata1, rdata2;
  reg [31:0] shadow [0:31];

  reg_file dut(.clk(clk), .waddr(waddr), .raddr1(raddr1), .raddr2(raddr2),
               .wen(wen), .wdata(wdata), .rdata1(rdata1), .rdata2(rdata2));

  integer i, a, b;
  initial begin
    waddr = 0; raddr1 = 0; raddr2 = 0; wen = 0; wdata = 0;
    for (i = 0; i < 32; i = i + 1) shadow[i] = 32'h0;

    for (i = 1; i < 32; i = i + 1) begin
      @(negedge clk);
      waddr = i[4:0]; wdata = i * 32'h01010101; wen = 1'b1;
      @(posedge clk); #0.1;
      shadow[i] = wdata;
    end
    @(negedge clk); wen = 0;

    @(negedge clk); waddr = 0; wdata = 32'hdeadbeef; wen = 1'b1;
    @(posedge clk); #0.1;
    @(negedge clk); wen = 0;

    for (i = 0; i < 2000; i = i + 1) begin
      @(negedge clk);
      a = $random & 31;
      b = $random & 31;
      raddr1 = a[4:0];
      raddr2 = b[4:0];
      #0.1;
      if (rdata1 !== shadow[a] || rdata2 !== shadow[b]) begin
        $display("ERROR i=%0d a=%0d b=%0d r1=%h exp=%h r2=%h exp=%h",
                 i, a, b, rdata1, shadow[a], rdata2, shadow[b]);
        $finish;
      end
    end
    $display("REG_FILE: PASS");
    $finish;
  end
endmodule
"#;

const SHIFTER_TB: &str = r#"`timescale 1ns/1ns
module shifter_lab_test;
  reg [31:0] A;
  reg [4:0] B;
  reg [1:0] op;
  wire [31:0] R;

  shifter dut(.A(A), .B(B), .Shiftop(op), .Result(R));

  integer i, j, k;
  reg [31:0] expected;
  initial begin
    for (j = 0; j < 4; j = j + 1) begin
      op = j[1:0];
      for (i = 0; i < 32; i = i + 1) begin
        B = i[4:0];
        for (k = 0; k < 200; k = k + 1) begin
          A = $random;
          #1;
          case (op)
            2'b00: expected = A << B;
            2'b01: expected = 32'd0;
            2'b10: expected = A >> B;
            2'b11: expected = $signed(A) >>> B;
          endcase
          if (R !== expected) begin
            $display("ERROR op=%b A=%h B=%0d R=%h expected=%h", op, A, B, R, expected);
            $finish;
          end
        end
      end
    end
    $display("SHIFTER: PASS");
    $finish;
  end
endmodule
"#;

const CPU_TB: &str = r#"`timescale 1ns/1ps
module cpu_lab_test;
  reg clk = 0;
  reg rst = 1;
  always #1 clk = ~clk;

  reg [31:0] imem [0:1023];
  reg [31:0] dmem [0:1023];

  wire [31:0] PC;
  wire [31:0] Instruction;
  wire [31:0] Address;
  wire        MemWrite;
  wire [31:0] Write_data;
  wire [3:0]  Write_strb;
  wire [31:0] Read_data;
  wire        MemRead;

  assign Instruction = imem[PC[11:2]];
  assign Read_data = dmem[Address[11:2]];

  simple_cpu dut(
    .clk(clk), .rst(rst), .PC(PC), .Instruction(Instruction),
    .Address(Address), .MemWrite(MemWrite), .Write_data(Write_data),
    .Write_strb(Write_strb), .Read_data(Read_data), .MemRead(MemRead)
  );

  always @(posedge clk)
    if (MemWrite) dmem[Address[11:2]] <= Write_data;

  integer i;
  initial begin
    for (i = 0; i < 1024; i = i + 1) begin
      imem[i] = 32'h00000013;
      dmem[i] = 32'h0;
    end
    imem[0] = 32'h00500093;
    imem[1] = 32'h00700113;
    imem[2] = 32'h002081b3;
    imem[3] = 32'h00300623;
    imem[4] = 32'h0000006f;

    #3 rst = 0;
    #30;
    if (dmem[3] !== 32'd12) begin
      $display("ERROR dmem[3]=%h", dmem[3]);
      $finish;
    end
    $display("CPU: PASS");
    $finish;
  end
endmodule
"#;
