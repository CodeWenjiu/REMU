use std::collections::HashMap;
use std::fmt::Write as _;

use nzea::Generator;
use rtl_core::InstructionBuffer::{Coupled, FallThrough, Registered};
use rtl_core::{
    BackendConfig, BpuConfig, BypassLevel, CoreConfig, CorePolicy, FrontendConfig, Isa,
    MemoryConfig, NzeaCore, Predecode, Xlen,
    back::int::{AluStyle, DivStyle, MulStyle},
};

const BASE: u64 = 0x8000_0000;
const MEM_BYTES: usize = 0x1_0000;
const MAX_CYCLES: u32 = 50_000;

#[test]
fn programs_commit_expected_trace() {
    for (xlen, has_m) in [
        (Xlen::Rv32, false),
        (Xlen::Rv64, false),
        (Xlen::Rv32, true),
        (Xlen::Rv64, true),
    ] {
        let (words, expected) = program(xlen, has_m);
        let tb = testbench(xlen, has_m, &words, &expected);
        let cfg = CoreConfig {
            isa: Isa {
                has_m,
                ..Isa::i(xlen)
            },
            policy: CorePolicy::BASELINE,
            reset_pc: 0x8000_0000,
        };
        nzea_test::simulate(&NzeaCore(cfg).elaborate(), NzeaCore::NAME, &tb);
    }
}

#[test]
fn pipelined_multiply_overlaps_division_without_losing_a_result() {
    let mut a = Asm::new();
    a.addi(1, 0, 7);
    a.addi(2, 0, 9);
    a.mul(3, 1, 2);
    a.mul(4, 2, 2);
    a.div(5, 1, 0);
    a.mul(3, 1, 1);
    a.add(6, 3, 4);
    a.div(7, 6, 1);
    a.mul(8, 1, 2);
    a.add(9, 7, 8);
    a.ebreak();
    let words = a.finish();
    for mul in [MulStyle::Balanced, MulStyle::Dsp, MulStyle::DeepPipe] {
        let mut policy = CorePolicy::BASELINE;
        policy.implementation.mul = mul;
        let cfg = CoreConfig {
            isa: Isa {
                has_m: true,
                ..Isa::i(Xlen::Rv32)
            },
            policy,
            reset_pc: BASE,
        };
        let tb = testbench(cfg.isa.xlen, true, &words, &reference(&words, cfg.isa.xlen))
            .replace(
                "!reset && !ibus_resp_valid",
                "!reset && (!ibus_resp_valid || ibus_resp_ready)",
            )
            .replace(
                "endmodule",
                r#"
  integer first_product = -1;
  always @(posedge clock) if (!reset && commit_msg_valid) begin
    if (commit_msg_bits_next_pc == 32'h8000000c) first_product = cycle_count;
    if (commit_msg_bits_next_pc == 32'h80000010 && cycle_count != first_product + 1)
      $fatal(1, "independent products retired %0d cycles apart", cycle_count - first_product);
  end
endmodule"#,
            );
        nzea_test::simulate(&NzeaCore(cfg).elaborate(), NzeaCore::NAME, &tb);
    }
}

#[test]
fn youngest_writer_wins_across_stalls_and_redirects() {
    let mut a = Asm::new();
    a.addi(1, 0, 63);
    a.addi(2, 0, 7);
    a.div(3, 1, 2);
    a.addi(4, 0, 123);
    a.mul(4, 1, 2);
    a.add(5, 4, 2);
    a.addi(6, 0, 42);
    a.div(6, 1, 2);
    a.sub(7, 5, 6);
    a.div(8, 1, 2);
    a.addi(8, 0, 19);
    a.addi(9, 0, 4);
    a.sub(10, 8, 9);
    a.addi(0, 1, 100);
    a.add(11, 0, 10);
    a.beq(11, 10, "redirect");
    a.addi(11, 0, -1);
    a.label("redirect");
    a.add(12, 11, 8);
    a.ebreak();
    let words = a.finish();
    for xlen in [Xlen::Rv32, Xlen::Rv64] {
        let tb = testbench(xlen, true, &words, &reference(&words, xlen)).replace(
            "!reset && !ibus_resp_valid",
            "!reset && (!ibus_resp_valid || ibus_resp_ready)",
        );
        for cq_depth in [2, 4] {
            for bypass in [BypassLevel::Execute, BypassLevel::Commit, BypassLevel::None] {
                let mut policy = CorePolicy::BASELINE;
                policy.backend.cq_depth = cq_depth;
                policy.backend.bypass = bypass;
                let cfg = CoreConfig {
                    isa: Isa {
                        has_m: true,
                        ..Isa::i(xlen)
                    },
                    policy,
                    reset_pc: BASE,
                };
                nzea_test::simulate(&NzeaCore(cfg).elaborate(), NzeaCore::NAME, &tb);
            }
        }
    }
}

fn blocking_policy() -> CorePolicy {
    let mut policy = CorePolicy::BASELINE;
    policy.frontend.bpu = None;
    policy.backend.cq_depth = 0;
    policy.implementation.mul = MulStyle::Iterative;
    policy
}

fn buffered_stores() -> CorePolicy {
    let mut policy = CorePolicy::BASELINE;
    policy.memory.store_buffer_depth = 2;
    policy
}

fn queued_memory() -> CorePolicy {
    let mut policy = CorePolicy::BASELINE;
    policy.backend = BackendConfig {
        bypass: BypassLevel::Commit,
        cq_depth: 8,
        per_entry_csr: true,
    };
    policy.memory = MemoryConfig {
        store_buffer_depth: 4,
        format_in_lsu: false,
    };
    policy.implementation.mul = MulStyle::DeepPipe;
    policy.implementation.div = DivStyle::Radix4;
    policy
}

#[test]
fn execution_policies_preserve_retirement() {
    let mut no_bypass = blocking_policy();
    no_bypass.backend.bypass = BypassLevel::None;
    no_bypass.backend.cq_depth = 2;

    let mut pipelined = queued_memory();
    pipelined.frontend = FrontendConfig {
        buffer: Registered(4),
        bpu: Some(BpuConfig {
            entries: 16,
            targets: 8,
            ras_depth: Some(3),
            return_entries: 4,
            predecode: Predecode::Both,
            btb_regs: true,
            protection: 0,
            ..BpuConfig::BASELINE
        }),
    };
    pipelined.implementation.alu = AluStyle::Fast;
    pipelined.implementation.operand_isolation = false;

    let mut fpga = CorePolicy::FPGA;
    fpga.implementation.div = DivStyle::EarlyOut;

    for policy in [
        no_bypass,
        pipelined,
        blocking_policy(),
        buffered_stores(),
        fpga,
    ] {
        for xlen in [Xlen::Rv32, Xlen::Rv64] {
            let (words, expected) = program(xlen, true);
            let tb = testbench(xlen, true, &words, &expected);
            let cfg = CoreConfig {
                isa: Isa {
                    has_m: true,
                    ..Isa::i(xlen)
                },
                policy,
                reset_pc: BASE,
            };
            nzea_test::simulate(&NzeaCore(cfg).elaborate(), NzeaCore::NAME, &tb);
        }
    }
}

#[test]
fn store_buffer_and_blocking_loads_preserve_conflicts_and_dependencies() {
    let mut short_queue = CorePolicy::BASELINE;
    short_queue.backend.cq_depth = 2;
    short_queue.memory.format_in_lsu = false;
    let policies = [
        buffered_stores(),
        queued_memory(),
        short_queue,
        blocking_policy(),
    ];
    for xlen in [Xlen::Rv32, Xlen::Rv64] {
        let words = store_buffer_program(xlen);
        let expected = reference(&words, xlen);
        for policy in policies {
            let cfg = CoreConfig {
                isa: Isa {
                    has_m: true,
                    ..Isa::i(xlen)
                },
                policy,
                reset_pc: BASE,
            };
            let tb = testbench(xlen, true, &words, &expected)
                .replace("(lfsr[0] | lfsr[4] | lfsr[8])", "(lfsr[0] & lfsr[4])");
            nzea_test::simulate(&NzeaCore(cfg).elaborate(), NzeaCore::NAME, &tb);
        }
    }
}

#[test]
fn history_predictors_survive_backpressure_and_cross_page_redirects() {
    use rtl_core::{Direction, TaggedTable, TargetPolicy};
    let mut a = Asm::new();
    a.addi(1, 0, 40);
    a.addi(2, 0, 3);
    a.jal(0, "loop");
    a.words.resize(0x1ff0 / 4, 0);
    a.label("loop");
    a.div(3, 1, 2);
    a.andi(4, 3, 1);
    a.beq(4, 0, "even");
    a.addi(5, 5, 1);
    a.label("even");
    a.addi(1, 1, -1);
    a.bne(1, 0, "loop");
    a.ebreak();
    let words = a.finish();
    let base = BpuConfig {
        entries: 16,
        targets: 8,
        protection: 0,
        snapshots: 2,
        target_policy: TargetPolicy::Conditional,
        speculative: true,
        hash: true,
        compact_target: true,
        ahead: true,
        ways: 2,
        piped_fill: true,
        ..BpuConfig::BASELINE
    };
    let mut tables = [None; 8];
    tables[0] = Some(TaggedTable {
        entries: 4,
        history: 3,
        tag: 4,
    });
    tables[1] = Some(TaggedTable {
        entries: 8,
        history: 11,
        tag: 5,
    });
    for bpu in [
        BpuConfig {
            direction: Direction::GShare { history: 1 },
            pht_regs: false,
            ..base
        },
        BpuConfig {
            direction: Direction::Tage {
                tables,
                counter_bits: 3,
                useful_bits: 1,
            },
            staged: true,
            pipelined: true,
            btb_regs: true,
            early_restart: true,
            ..base
        },
    ] {
        for (xlen, buffer) in [
            (Xlen::Rv32, Coupled),
            (Xlen::Rv64, Registered(2)),
            (Xlen::Rv32, FallThrough(2)),
            (Xlen::Rv64, FallThrough(4)),
        ] {
            let cfg = CoreConfig {
                isa: Isa {
                    has_m: true,
                    ..Isa::i(xlen)
                },
                policy: CorePolicy {
                    frontend: FrontendConfig {
                        buffer,
                        bpu: Some(bpu),
                    },
                    ..CorePolicy::BASELINE
                },
                reset_pc: BASE,
            };
            let tb = testbench(xlen, true, &words, &reference(&words, xlen)).replace(
                "!reset && !ibus_resp_valid",
                "!reset && (!ibus_resp_valid || ibus_resp_ready) && (lfsr[2] || lfsr[7])",
            );
            nzea_test::simulate(&NzeaCore(cfg).elaborate(), NzeaCore::NAME, &tb);
        }
    }
}

#[test]
fn interrupt_cancels_the_divide_before_reusing_its_queue_slot() {
    let words = [
        u_type(0, 5, 0x17),
        i_type(40, 5, 0, 5, 0x13),
        i_type(0x305, 5, 1, 0, 0x73),
        i_type(128, 0, 0, 6, 0x13),
        i_type(0x304, 6, 1, 0, 0x73),
        i_type(0x300, 8, 6, 0, 0x73),
        r_type(1, 6, 5, 5, 7, 0x33),
        i_type(1, 7, 0, 8, 0x13),
        0x0010_0073,
        0,
        i_type(4, 0, 0, 6, 0x13),
        r_type(1, 6, 6, 5, 9, 0x33),
        0x3020_0073,
    ];
    let expected = [
        (4, 5, BASE),
        (8, 5, BASE + 40),
        (12, 0, 0),
        (16, 6, 128),
        (20, 0, 0),
        (40, 0, 0),
        (44, 6, 4),
        (48, 9, 1),
        (24, 0, 0),
        (28, 7, (BASE + 40) / 4),
        (32, 8, (BASE + 40) / 4 + 1),
    ]
    .map(|(pc, rd, value)| Expected {
        next_pc: BASE + pc,
        rd,
        value,
    });
    let cfg = CoreConfig {
        isa: Isa {
            has_m: true,
            ..Isa::i(Xlen::Rv32)
        },
        policy: CorePolicy::BASELINE,
        reset_pc: BASE,
    };
    let tb = testbench(cfg.isa.xlen, true, &words, &expected)
        .replace(
            "!reset && !ibus_resp_valid",
            "!reset && (!ibus_resp_valid || ibus_resp_ready)",
        )
        .replace("irq = 32'h0;", "irq = 32'h80;")
        .replace(
            "endmodule",
            r#"
  always @(negedge clock) if (commit_count >= 6) irq = 0;
  always @(posedge clock) if (!reset && commit_msg_valid && commit_msg_bits_next_pc == 32'h80000028)
    if (dut.core.back.int_0.divBusy !== 1'b1) $fatal(1, "interrupt missed the in-flight divide");
endmodule"#,
        );
    nzea_test::simulate(&NzeaCore(cfg).elaborate(), NzeaCore::NAME, &tb);
}

fn simulate_compressed(xlen: Xlen, has_m: bool, tb: &str) {
    for (buffer, bpu) in [
        (Coupled, None),
        (Registered(2), None),
        (Registered(8), None),
        (FallThrough(2), None),
        (FallThrough(8), None),
        (Coupled, Some(BpuConfig::BASELINE)),
        (Registered(2), Some(BpuConfig::BASELINE)),
    ] {
        let cfg = CoreConfig {
            isa: Isa {
                has_m,
                has_c: true,
                ..Isa::i(xlen)
            },
            policy: CorePolicy {
                frontend: FrontendConfig { buffer, bpu },
                ..CorePolicy::BASELINE
            },
            reset_pc: BASE + 2,
        };
        let tb = tb.replace("BPU_ENABLED", if bpu.is_some() { "1'b1" } else { "1'b0" });
        nzea_test::simulate(&NzeaCore(cfg).elaborate(), NzeaCore::NAME, &tb);
    }
}

#[test]
fn compressed_loop_predicts_upper_halfword_and_recovers_on_exit() {
    let init = i_type(8, 0, 0, 8, 0x13);
    let decrement = i_type(-1, 8, 0, 8, 0x13);
    let c_bnez_x8_back_four = 0xfc75;
    let words = [
        init << 16,
        (decrement << 16) | (init >> 16),
        (c_bnez_x8_back_four << 16) | (decrement >> 16),
        0x4495,
    ];
    let mut expected = Vec::new();
    let mut commit = |pc: u64, rd, value| {
        expected.push(Expected {
            next_pc: BASE + pc,
            rd,
            value,
        });
    };
    commit(6, 8, 8);
    for remaining in (0..8).rev() {
        commit(10, 8, remaining);
        commit(if remaining == 0 { 12 } else { 6 }, 0, 0);
    }
    commit(14, 9, 5);
    for xlen in [Xlen::Rv32, Xlen::Rv64] {
        let tb = testbench(xlen, false, &words, &expected).replace(
            "endmodule",
            r#"
  bit predicted, recovered;
  always @(posedge clock) if (!reset) begin
    if (dut.core.front.ifu.out_valid && dut.core.front.ifu.out_ready &&
        dut.core.front.ifu.out_bits_pc == 32'h8000000a &&
        dut.core.front.ifu.out_bits_next_pc == 32'h80000006)
      predicted <= 1;
    if (predicted && dut.core.front.flush_valid && dut.core.front.flush_next_pc == 32'h8000000c)
      recovered <= 1;
    if (commit_msg_valid && commit_msg_bits_next_pc == 32'h8000000e &&
        (predicted != BPU_ENABLED || recovered != BPU_ENABLED))
      $fatal(1, "BPU=%b predicted=%b recovered=%b", BPU_ENABLED, predicted, recovered);
  end
endmodule"#,
        );
        simulate_compressed(xlen, false, &tb);
    }
}

#[test]
fn compressed_interrupt_returns_to_upper_halfword() {
    let setup = [
        u_type(0, 5, 0x17),
        i_type(30, 5, 0, 5, 0x13),
        i_type(0x305, 5, 1, 0, 0x73),
        i_type(128, 0, 0, 6, 0x13),
        i_type(0x304, 6, 1, 0, 0x73),
        i_type(0x300, 8, 6, 0, 0x73),
    ];
    let mut words = [0u32; 10];
    for (i, insn) in setup.into_iter().enumerate() {
        words[i] |= insn << 16;
        words[i + 1] = insn >> 16;
    }
    words[6] |= 0x4409_0000;
    words[8] = i_type(0x341, 0, 2, 7, 0x73);
    words[9] = 0x3020_0073;
    let expected = [
        (6, 5, BASE + 2),
        (10, 5, BASE + 32),
        (14, 0, 0),
        (18, 6, 128),
        (22, 0, 0),
        (32, 0, 0),
        (36, 7, BASE + 26),
        (26, 0, 0),
        (28, 8, 2),
    ]
    .map(|(pc, rd, value)| Expected {
        next_pc: BASE + pc,
        rd,
        value,
    });
    for xlen in [Xlen::Rv32, Xlen::Rv64] {
        let tb = testbench(xlen, false, &words, &expected)
            .replace("irq = 32'h0;", "irq = 32'h80;")
            .replace(
                "  always #5 clock",
                "  always @(negedge clock) if (commit_count >= 6) irq = 0;\n  always #5 clock",
            );
        simulate_compressed(xlen, false, &tb);
    }
}

#[test]
fn compressed_fetch_crosses_words_and_redirects_to_halfwords() {
    let addi = i_type(7, 9, 0, 10, 0x13);
    let auipc = u_type(0, 5, 0x17);
    let words = [
        0x4409_0000,
        0xfc7d_147d,
        (addi << 16) | 0x4495,
        (auipc << 16) | (addi >> 16),
        0x02b1_0000 | (auipc >> 16),
        0x0000_9282,
        0x8306_0000,
        j_type(6, 7),
        0x0305_0000,
    ];
    let expected = [
        (4, 8, 2),
        (6, 8, 1),
        (4, 0, 0),
        (6, 8, 0),
        (8, 0, 0),
        (10, 9, 5),
        (14, 10, 12),
        (18, 5, BASE + 14),
        (20, 5, BASE + 26),
        (26, 1, BASE + 22),
        (28, 6, BASE + 22),
        (34, 7, BASE + 32),
        (36, 6, BASE + 23),
    ]
    .map(|(pc, rd, value)| Expected {
        next_pc: BASE + pc,
        rd,
        value,
    });
    for xlen in [Xlen::Rv32, Xlen::Rv64] {
        let tb = testbench(xlen, true, &words, &expected);
        simulate_compressed(xlen, true, &tb);
    }
}

struct Expected {
    next_pc: u64,
    rd: u32,
    value: u64,
}

enum Target {
    Branch { f3: u32, rs1: u32, rs2: u32 },
    Jump { rd: u32 },
}

struct Fixup {
    at: usize,
    label: &'static str,
    target: Target,
}

struct Asm {
    words: Vec<u32>,
    labels: HashMap<&'static str, u32>,
    fixups: Vec<Fixup>,
}

fn r_type(f7: u32, rs2: u32, rs1: u32, f3: u32, rd: u32, op: u32) -> u32 {
    (f7 << 25) | (rs2 << 20) | (rs1 << 15) | (f3 << 12) | (rd << 7) | op
}

fn i_type(imm: i64, rs1: u32, f3: u32, rd: u32, op: u32) -> u32 {
    let imm = (imm as u32) & 0xfff;
    (imm << 20) | (rs1 << 15) | (f3 << 12) | (rd << 7) | op
}

fn s_type(imm: i64, rs2: u32, rs1: u32, f3: u32, op: u32) -> u32 {
    let imm = imm as u32;
    (((imm >> 5) & 0x7f) << 25) | (rs2 << 20) | (rs1 << 15) | (f3 << 12) | ((imm & 0x1f) << 7) | op
}

fn b_type(imm: i64, rs2: u32, rs1: u32, f3: u32) -> u32 {
    let imm = imm as u32;
    let b12 = (imm >> 12) & 1;
    let b11 = (imm >> 11) & 1;
    let b10_5 = (imm >> 5) & 0x3f;
    let b4_1 = (imm >> 1) & 0xf;
    (b12 << 31)
        | (b10_5 << 25)
        | (rs2 << 20)
        | (rs1 << 15)
        | (f3 << 12)
        | (b4_1 << 8)
        | (b11 << 7)
        | 0x63
}

fn u_type(imm20: u32, rd: u32, op: u32) -> u32 {
    ((imm20 & 0xf_ffff) << 12) | (rd << 7) | op
}

fn j_type(imm: i64, rd: u32) -> u32 {
    let imm = imm as u32;
    let b20 = (imm >> 20) & 1;
    let b19_12 = (imm >> 12) & 0xff;
    let b11 = (imm >> 11) & 1;
    let b10_1 = (imm >> 1) & 0x3ff;
    (b20 << 31) | (b10_1 << 21) | (b11 << 20) | (b19_12 << 12) | (rd << 7) | 0x6f
}

impl Asm {
    fn new() -> Self {
        Self {
            words: Vec::new(),
            labels: HashMap::new(),
            fixups: Vec::new(),
        }
    }

    fn label(&mut self, name: &'static str) {
        assert!(
            self.labels
                .insert(name, self.words.len() as u32 * 4)
                .is_none()
        );
    }

    fn emit(&mut self, word: u32) {
        self.words.push(word);
    }

    fn r(&mut self, f7: u32, rs2: u32, rs1: u32, f3: u32, rd: u32, op: u32) {
        self.emit(r_type(f7, rs2, rs1, f3, rd, op));
    }

    fn i(&mut self, imm: i64, rs1: u32, f3: u32, rd: u32, op: u32) {
        self.emit(i_type(imm, rs1, f3, rd, op));
    }

    fn s(&mut self, imm: i64, rs2: u32, rs1: u32, f3: u32) {
        self.emit(s_type(imm, rs2, rs1, f3, 0x23));
    }

    fn auipc(&mut self, rd: u32, imm20: u32) {
        self.emit(u_type(imm20, rd, 0x17));
    }

    fn jal(&mut self, rd: u32, label: &'static str) {
        let at = self.words.len();
        self.words.push(0);
        self.fixups.push(Fixup {
            at,
            label,
            target: Target::Jump { rd },
        });
    }

    fn branch(&mut self, f3: u32, rs1: u32, rs2: u32, label: &'static str) {
        let at = self.words.len();
        self.words.push(0);
        self.fixups.push(Fixup {
            at,
            label,
            target: Target::Branch { f3, rs1, rs2 },
        });
    }

    fn jalr(&mut self, rd: u32, rs1: u32, imm: i64) {
        self.i(imm, rs1, 0, rd, 0x67);
    }

    fn beq(&mut self, rs1: u32, rs2: u32, label: &'static str) {
        self.branch(0, rs1, rs2, label);
    }

    fn bne(&mut self, rs1: u32, rs2: u32, label: &'static str) {
        self.branch(1, rs1, rs2, label);
    }

    fn blt(&mut self, rs1: u32, rs2: u32, label: &'static str) {
        self.branch(4, rs1, rs2, label);
    }

    fn bltu(&mut self, rs1: u32, rs2: u32, label: &'static str) {
        self.branch(6, rs1, rs2, label);
    }

    fn lb(&mut self, rd: u32, rs1: u32, imm: i64) {
        self.i(imm, rs1, 0, rd, 0x03);
    }

    fn lh(&mut self, rd: u32, rs1: u32, imm: i64) {
        self.i(imm, rs1, 1, rd, 0x03);
    }

    fn lw(&mut self, rd: u32, rs1: u32, imm: i64) {
        self.i(imm, rs1, 2, rd, 0x03);
    }

    fn ld(&mut self, rd: u32, rs1: u32, imm: i64) {
        self.i(imm, rs1, 3, rd, 0x03);
    }

    fn lbu(&mut self, rd: u32, rs1: u32, imm: i64) {
        self.i(imm, rs1, 4, rd, 0x03);
    }

    fn lhu(&mut self, rd: u32, rs1: u32, imm: i64) {
        self.i(imm, rs1, 5, rd, 0x03);
    }

    fn lwu(&mut self, rd: u32, rs1: u32, imm: i64) {
        self.i(imm, rs1, 6, rd, 0x03);
    }

    fn sb(&mut self, rs2: u32, rs1: u32, imm: i64) {
        self.s(imm, rs2, rs1, 0);
    }

    fn sh(&mut self, rs2: u32, rs1: u32, imm: i64) {
        self.s(imm, rs2, rs1, 1);
    }

    fn sw(&mut self, rs2: u32, rs1: u32, imm: i64) {
        self.s(imm, rs2, rs1, 2);
    }

    fn sd(&mut self, rs2: u32, rs1: u32, imm: i64) {
        self.s(imm, rs2, rs1, 3);
    }

    fn addi(&mut self, rd: u32, rs1: u32, imm: i64) {
        self.i(imm, rs1, 0, rd, 0x13);
    }

    fn ori(&mut self, rd: u32, rs1: u32, imm: i64) {
        self.i(imm, rs1, 6, rd, 0x13);
    }

    fn andi(&mut self, rd: u32, rs1: u32, imm: i64) {
        self.i(imm, rs1, 7, rd, 0x13);
    }

    fn slli(&mut self, rd: u32, rs1: u32, shamt: i64) {
        self.i(shamt, rs1, 1, rd, 0x13);
    }

    fn fence(&mut self) {
        self.emit(0x0000_000f);
    }

    fn csrrw(&mut self, rd: u32, csr: u32, rs1: u32) {
        self.i(csr as i64, rs1, 1, rd, 0x73);
    }

    fn csrrs(&mut self, rd: u32, csr: u32, rs1: u32) {
        self.i(csr as i64, rs1, 2, rd, 0x73);
    }

    fn add(&mut self, rd: u32, rs1: u32, rs2: u32) {
        self.r(0, rs2, rs1, 0, rd, 0x33);
    }

    fn sub(&mut self, rd: u32, rs1: u32, rs2: u32) {
        self.r(0x20, rs2, rs1, 0, rd, 0x33);
    }

    fn xor(&mut self, rd: u32, rs1: u32, rs2: u32) {
        self.r(0, rs2, rs1, 4, rd, 0x33);
    }

    fn mul(&mut self, rd: u32, rs1: u32, rs2: u32) {
        self.r(1, rs2, rs1, 0, rd, 0x33);
    }

    fn mulh(&mut self, rd: u32, rs1: u32, rs2: u32) {
        self.r(1, rs2, rs1, 1, rd, 0x33);
    }

    fn mulhsu(&mut self, rd: u32, rs1: u32, rs2: u32) {
        self.r(1, rs2, rs1, 2, rd, 0x33);
    }

    fn mulhu(&mut self, rd: u32, rs1: u32, rs2: u32) {
        self.r(1, rs2, rs1, 3, rd, 0x33);
    }

    fn div(&mut self, rd: u32, rs1: u32, rs2: u32) {
        self.r(1, rs2, rs1, 4, rd, 0x33);
    }

    fn divu(&mut self, rd: u32, rs1: u32, rs2: u32) {
        self.r(1, rs2, rs1, 5, rd, 0x33);
    }

    fn rem(&mut self, rd: u32, rs1: u32, rs2: u32) {
        self.r(1, rs2, rs1, 6, rd, 0x33);
    }

    fn remu(&mut self, rd: u32, rs1: u32, rs2: u32) {
        self.r(1, rs2, rs1, 7, rd, 0x33);
    }

    fn mulw(&mut self, rd: u32, rs1: u32, rs2: u32) {
        self.r(1, rs2, rs1, 0, rd, 0x3b);
    }

    fn divw(&mut self, rd: u32, rs1: u32, rs2: u32) {
        self.r(1, rs2, rs1, 4, rd, 0x3b);
    }

    fn divuw(&mut self, rd: u32, rs1: u32, rs2: u32) {
        self.r(1, rs2, rs1, 5, rd, 0x3b);
    }

    fn remw(&mut self, rd: u32, rs1: u32, rs2: u32) {
        self.r(1, rs2, rs1, 6, rd, 0x3b);
    }

    fn remuw(&mut self, rd: u32, rs1: u32, rs2: u32) {
        self.r(1, rs2, rs1, 7, rd, 0x3b);
    }

    fn ebreak(&mut self) {
        self.emit(0x0010_0073);
    }

    fn finish(mut self) -> Vec<u32> {
        for fixup in self.fixups {
            let target = self.labels[fixup.label] as i64;
            let pc = fixup.at as i64 * 4;
            let offset = target - pc;
            self.words[fixup.at] = match fixup.target {
                Target::Branch { f3, rs1, rs2 } => b_type(offset, rs2, rs1, f3),
                Target::Jump { rd } => j_type(offset, rd),
            };
        }
        self.words
    }
}

fn store_buffer_program(xlen: Xlen) -> Vec<u32> {
    let rv64 = xlen == Xlen::Rv64;
    let mut a = Asm::new();
    a.auipc(31, 1);

    a.addi(1, 0, 0x123);
    a.sw(1, 31, 0);
    a.addi(2, 0, 0x80);
    a.sb(2, 31, 4);
    a.addi(3, 0, -1);
    a.sh(3, 31, 6);
    a.lb(4, 31, 4);
    a.lbu(5, 31, 4);
    a.lh(6, 31, 6);
    a.lhu(7, 31, 6);
    a.lw(8, 31, 4);
    a.add(9, 4, 5);

    if rv64 {
        a.addi(10, 0, -1);
        a.sd(10, 31, 8);
        a.ld(11, 31, 8);
        a.lw(12, 31, 8);
        a.lwu(13, 31, 8);
        a.lb(14, 31, 15);
        a.lbu(15, 31, 15);
        a.lh(16, 31, 14);
        a.lhu(17, 31, 14);
    }

    a.addi(18, 0, -1);
    a.sw(18, 31, 16);
    a.lh(19, 31, 18);
    a.addi(20, 0, 0x44);
    a.sw(20, 31, 16);
    a.lw(21, 31, 16);
    a.lh(22, 31, 18);

    for i in 0..8u32 {
        a.addi(i + 1, 0, 0x11 * i64::from(i + 1));
    }
    for i in 0..8u32 {
        a.sb(i + 1, 31, 24 + i64::from(i));
    }
    a.lw(9, 31, 24);
    a.lw(10, 31, 28);
    a.lb(11, 31, 31);
    a.lbu(12, 31, 31);
    a.lh(13, 31, 30);
    a.lhu(14, 31, 30);
    if rv64 {
        a.ld(15, 31, 24);
    }

    a.addi(1, 0, 4);
    a.addi(2, 0, 0);
    a.label("mem_loop");
    a.add(2, 2, 1);
    a.sw(2, 31, 32);
    a.lw(3, 31, 32);
    a.addi(1, 1, -1);
    a.bne(1, 0, "mem_loop");
    a.add(4, 3, 2);

    a.addi(6, 0, 0);
    a.lb(5, 31, 31);
    a.blt(5, 6, "neg_byte");
    a.addi(7, 0, 0x7ff);
    a.label("neg_byte");
    a.addi(8, 7, 1);

    a.mul(24, 3, 2);
    a.addi(25, 0, 7);
    a.div(26, 24, 25);
    a.rem(27, 24, 25);
    a.mul(28, 26, 27);
    a.sw(28, 31, 36);
    a.lw(29, 31, 36);
    a.lh(30, 31, 38);
    if rv64 {
        a.addi(23, 0, -7);
        a.divw(17, 23, 27);
        a.remw(18, 23, 27);
        a.mulw(19, 17, 18);
        a.sw(19, 31, 40);
        a.lw(20, 31, 40);
        a.lh(21, 31, 42);
    }

    a.addi(23, 0, 5);
    a.csrrw(24, 0x340, 29);
    a.csrrs(25, 0x340, 0);
    a.add(26, 25, 24);
    a.csrrw(27, 0x340, 23);
    a.csrrs(28, 0x340, 0);
    a.add(30, 28, 27);

    a.addi(23, 0, 0x5c);
    a.sb(23, 31, 44);
    a.fence();
    a.lb(29, 31, 44);
    a.addi(30, 29, 1);

    a.ebreak();
    a.finish()
}

fn program(xlen: Xlen, has_m: bool) -> (Vec<u32>, Vec<Expected>) {
    let rv64 = xlen == Xlen::Rv64;
    let mut a = Asm::new();
    a.label("start");
    a.auipc(31, 1);
    a.addi(1, 0, 5);
    a.addi(2, 1, 3);
    a.add(3, 2, 1);
    a.sub(4, 3, 2);
    a.xor(5, 4, 1);
    a.ori(6, 5, 0x55);
    a.andi(7, 6, 0x0f);
    a.beq(7, 1, "branch_taken");
    a.addi(8, 0, 0x7ff);
    a.addi(9, 0, 0x7ff);
    a.label("branch_taken");
    a.addi(8, 1, 1);

    a.addi(9, 0, 0x123);
    a.sw(9, 31, 0);
    a.lw(10, 31, 0);
    a.add(11, 10, 9);
    a.sb(11, 31, 4);
    a.lb(12, 31, 4);
    a.lbu(13, 31, 4);
    a.addi(14, 0, 0x80);
    a.sb(14, 31, 5);
    a.lb(15, 31, 5);
    a.lbu(16, 31, 5);
    a.sh(11, 31, 6);
    a.lh(17, 31, 6);
    a.lhu(18, 31, 6);
    a.sw(11, 31, 8);
    a.lw(19, 31, 8);
    a.addi(20, 0, -1);
    a.sh(20, 31, 10);
    a.lh(21, 31, 10);
    a.lhu(22, 31, 10);
    if rv64 {
        a.addi(23, 0, 0x456);
        a.sd(23, 31, 16);
        a.ld(24, 31, 16);
        a.lw(25, 31, 16);
        a.lwu(26, 31, 16);
        a.addi(27, 0, -1);
        a.sw(27, 31, 24);
        a.lw(28, 31, 24);
        a.lwu(29, 31, 24);
    } else {
        a.addi(27, 0, -1);
        a.sw(27, 31, 24);
        a.lw(28, 31, 24);
    }
    a.lw(23, 31, 0);
    a.add(24, 23, 23);
    a.sw(24, 31, 12);
    a.lw(25, 31, 12);
    a.addi(26, 25, 1);
    a.sb(26, 31, 13);
    a.lw(27, 31, 12);
    a.fence();

    a.beq(1, 2, "poison_branch");
    a.bne(1, 2, "branch_pair");
    a.label("poison_branch");
    a.addi(28, 0, 0x7ff);
    a.addi(29, 0, 0x7ff);
    a.label("branch_pair");
    a.addi(28, 1, 2);

    a.addi(29, 0, 0);
    a.addi(30, 0, 3);
    a.label("loop");
    a.add(29, 29, 30);
    a.addi(30, 30, -1);
    a.bne(30, 0, "loop");

    a.jal(5, "after_jal");
    a.addi(6, 0, 0x7ff);
    a.label("after_jal");
    a.auipc(4, 0);
    a.addi(4, 4, 16);
    a.jalr(7, 4, 0);
    a.addi(6, 0, 0x7ff);
    a.label("after_jalr");
    a.addi(7, 7, 0);

    a.addi(10, 0, -1);
    a.addi(11, 0, 1);
    a.blt(10, 11, "signed_lt");
    a.addi(12, 0, 0x7ff);
    a.label("signed_lt");
    a.bltu(11, 10, "unsigned_lt");
    a.addi(12, 0, 0x7ff);
    a.label("unsigned_lt");

    if has_m {
        let width = xlen.width();
        a.addi(1, 0, 7);
        a.addi(2, 0, -3);
        a.mul(3, 1, 2);
        a.mulh(4, 1, 2);
        a.mulhsu(5, 2, 1);
        a.mulhu(6, 1, 2);
        a.div(7, 2, 1);
        a.rem(8, 2, 1);
        a.addi(9, 0, 100);
        a.addi(10, 0, 7);
        a.div(11, 9, 10);
        a.rem(12, 9, 10);
        a.divu(13, 2, 1);
        a.remu(14, 2, 1);
        a.addi(15, 0, 0);
        a.div(16, 9, 15);
        a.rem(17, 9, 15);
        a.addi(18, 0, -1);
        a.addi(19, 0, 1);
        a.slli(20, 19, i64::from(width - 1));
        a.div(21, 20, 18);
        a.rem(22, 20, 18);
        a.mul(23, 11, 12);
        a.add(24, 23, 3);
        a.addi(25, 0, 9);
        a.mul(26, 25, 25);
        a.add(27, 26, 26);
        if rv64 {
            a.addi(1, 0, -7);
            a.addi(2, 0, 3);
            a.mulw(3, 1, 2);
            a.divw(4, 1, 2);
            a.remw(5, 1, 2);
            a.divuw(6, 1, 2);
            a.remuw(7, 1, 2);
            a.addi(8, 0, 1);
            a.slli(9, 8, 31);
            a.addi(10, 0, -1);
            a.divw(11, 9, 10);
            a.remw(12, 9, 10);
        }
    }
    a.ebreak();

    let words = a.finish();
    let expected = reference(&words, xlen);
    (words, expected)
}

fn sext(value: u64, bits: u32) -> i64 {
    let shift = 64 - bits;
    ((value << shift) as i64) >> shift
}

fn sign_extend_width(value: u64, width: u32) -> i128 {
    if width == 32 {
        i128::from(value as u32 as i32)
    } else {
        i128::from(value as i64)
    }
}

fn sext32(value: u32) -> u64 {
    i64::from(value as i32) as u64
}

fn mul_div(width: u32, f3: u32, a: u64, b: u64) -> u64 {
    let mask = if width == 32 {
        u64::from(u32::MAX)
    } else {
        u64::MAX
    };
    let sa = sign_extend_width(a, width);
    let sb = sign_extend_width(b, width);
    let value = match f3 {
        0 => a.wrapping_mul(b),
        1 => ((sa * sb) >> width) as u64,
        2 => ((sa * i128::from(b)) >> width) as u64,
        3 => ((u128::from(a) * u128::from(b)) >> width) as u64,
        4 => {
            let min = -(1i128 << (width - 1));
            if sb == 0 {
                u64::MAX
            } else if sa == min && sb == -1 {
                min as u64
            } else {
                (sa / sb) as u64
            }
        }
        5 => a.checked_div(b).unwrap_or(u64::MAX),
        6 => {
            let min = -(1i128 << (width - 1));
            if sb == 0 {
                a
            } else if sa == min && sb == -1 {
                0
            } else {
                (sa % sb) as u64
            }
        }
        7 => {
            if b == 0 {
                a
            } else {
                a % b
            }
        }
        _ => panic!("unexpected M function"),
    };
    value & mask
}

fn divw(a: u32, b: u32) -> u32 {
    let sa = a as i32;
    let sb = b as i32;
    if sb == 0 {
        u32::MAX
    } else if sa == i32::MIN && sb == -1 {
        i32::MIN as u32
    } else {
        (sa / sb) as u32
    }
}

fn remw(a: u32, b: u32) -> u32 {
    let sa = a as i32;
    let sb = b as i32;
    if sb == 0 {
        a
    } else if sa == i32::MIN && sb == -1 {
        0
    } else {
        (sa % sb) as u32
    }
}

fn divuw(a: u32, b: u32) -> u32 {
    a.checked_div(b).unwrap_or(u32::MAX)
}

fn remuw(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { a % b }
}

struct Model {
    regs: [u64; 32],
    csrs: HashMap<u32, u64>,
    pc: u64,
    mem: Vec<u8>,
    width: u32,
    mask: u64,
}

struct Step {
    next_pc: u64,
    rd_index: u32,
    value: u64,
    stop: bool,
}

impl Model {
    fn new(words: &[u32], width: u32) -> Self {
        assert!(words.len() * 4 <= MEM_BYTES);
        let mut mem = vec![0u8; MEM_BYTES];
        for (i, word) in words.iter().enumerate() {
            mem[i * 4..i * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }
        Self {
            regs: [0; 32],
            csrs: HashMap::new(),
            pc: BASE,
            mem,
            width,
            mask: if width == 32 {
                u64::from(u32::MAX)
            } else {
                u64::MAX
            },
        }
    }

    fn read_csr(&self, addr: u32) -> u64 {
        match addr {
            0x300 => self.csrs.get(&addr).copied().unwrap_or(0x1800) & self.mask,
            0x304 | 0x305 | 0x340 | 0x341 | 0x342 | 0x344 => {
                self.csrs.get(&addr).copied().unwrap_or(0) & self.mask
            }
            _ => 0,
        }
    }

    fn write_csr(&mut self, addr: u32, value: u64) {
        if matches!(addr, 0x300 | 0x304 | 0x305 | 0x340 | 0x341 | 0x342) {
            self.csrs.insert(addr, value & self.mask);
        }
    }

    fn index(&self, addr: u64, size: u64) -> usize {
        assert!(
            addr >= BASE && addr + size <= BASE + MEM_BYTES as u64,
            "address {addr:#x} outside modeled memory"
        );
        (addr - BASE) as usize
    }

    fn read(&self, addr: u64, size: u64) -> u64 {
        let idx = self.index(addr, size);
        let mut value = 0u64;
        for i in 0..size as usize {
            value |= u64::from(self.mem[idx + i]) << (8 * i);
        }
        value
    }

    fn write(&mut self, addr: u64, size: u64, value: u64) {
        let idx = self.index(addr, size);
        for i in 0..size as usize {
            self.mem[idx + i] = (value >> (8 * i)) as u8;
        }
    }

    fn write_back(&mut self, rd: u32, value: u64) -> (u32, u64) {
        let value = value & self.mask;
        if rd != 0 {
            self.regs[rd as usize] = value;
        }
        (rd, value)
    }

    fn step(&mut self, inst: u32) -> Step {
        let opcode = inst & 0x7f;
        let rd = (inst >> 7) & 0x1f;
        let f3 = (inst >> 12) & 7;
        let rs1 = (inst >> 15) & 0x1f;
        let rs2 = (inst >> 20) & 0x1f;
        let f7 = (inst >> 25) & 0x7f;
        let imm_i = sext(u64::from((inst >> 20) & 0xfff), 12);
        let imm_s = sext(
            u64::from((((inst >> 25) & 0x7f) << 5) | ((inst >> 7) & 0x1f)),
            12,
        );
        let imm_b = sext(
            u64::from(
                (((inst >> 31) & 1) << 12)
                    | (((inst >> 7) & 1) << 11)
                    | (((inst >> 25) & 0x3f) << 5)
                    | (((inst >> 8) & 0xf) << 1),
            ),
            13,
        );
        let imm_u = i64::from((inst & 0xffff_f000) as i32);
        let imm_j = sext(
            u64::from(
                (((inst >> 31) & 1) << 20)
                    | (((inst >> 12) & 0xff) << 12)
                    | (((inst >> 20) & 1) << 11)
                    | (((inst >> 21) & 0x3ff) << 1),
            ),
            21,
        );

        let fall = self.pc.wrapping_add(4) & self.mask;
        let mut next = fall;
        let mut rd_index = 0;
        let mut value = 0;
        let mut stop = false;
        let width = self.width;
        let mask = self.mask;

        match opcode {
            0x17 => {
                let result = self.pc.wrapping_add(imm_u as u64) & mask;
                (rd_index, value) = self.write_back(rd, result);
            }
            0x6f => {
                let target = self.pc.wrapping_add(imm_j as u64) & mask;
                (rd_index, value) = self.write_back(rd, fall);
                next = target;
            }
            0x67 => {
                assert_eq!(f3, 0);
                let base = self.regs[rs1 as usize];
                let target = base.wrapping_add(imm_i as u64) & !1 & mask;
                (rd_index, value) = self.write_back(rd, fall);
                next = target;
            }
            0x63 => {
                let a = self.regs[rs1 as usize];
                let b = self.regs[rs2 as usize];
                let taken = match f3 {
                    0 => a == b,
                    1 => a != b,
                    4 => sign_extend_width(a, width) < sign_extend_width(b, width),
                    5 => sign_extend_width(a, width) >= sign_extend_width(b, width),
                    6 => a < b,
                    7 => a >= b,
                    _ => panic!("unknown branch"),
                };
                if taken {
                    next = self.pc.wrapping_add(imm_b as u64) & mask;
                }
            }
            0x03 => {
                let addr = self.regs[rs1 as usize].wrapping_add(imm_i as u64) & mask;
                let result = match f3 {
                    0 => sext(self.read(addr, 1), 8) as u64,
                    1 => sext(self.read(addr, 2), 16) as u64,
                    2 => sext(self.read(addr, 4), 32) as u64,
                    3 => {
                        assert_eq!(width, 64);
                        self.read(addr, 8)
                    }
                    4 => self.read(addr, 1),
                    5 => self.read(addr, 2),
                    6 => {
                        assert_eq!(width, 64);
                        self.read(addr, 4)
                    }
                    _ => panic!("unknown load"),
                };
                (rd_index, value) = self.write_back(rd, result);
            }
            0x23 => {
                let addr = self.regs[rs1 as usize].wrapping_add(imm_s as u64) & mask;
                let data = self.regs[rs2 as usize];
                let size = match f3 {
                    0 => 1,
                    1 => 2,
                    2 => 4,
                    3 => 8,
                    _ => panic!("unknown store"),
                };
                self.write(addr, size, data);
            }
            0x13 => {
                let a = self.regs[rs1 as usize];
                let shamt_mask = if width == 64 { 0x3f } else { 0x1f };
                let shamt = (inst >> 20) & shamt_mask;
                let result = match f3 {
                    0 => a.wrapping_add(imm_i as u64),
                    1 => a << shamt,
                    2 => u64::from(sign_extend_width(a, width) < i128::from(imm_i)),
                    3 => u64::from(a < (imm_i as u64 & mask)),
                    4 => a ^ (imm_i as u64),
                    5 => {
                        if (inst >> 30) & 1 != 0 {
                            (sign_extend_width(a, width) >> shamt) as u64
                        } else {
                            a >> shamt
                        }
                    }
                    6 => a | (imm_i as u64),
                    7 => a & (imm_i as u64),
                    _ => panic!("unknown ALU immediate"),
                };
                (rd_index, value) = self.write_back(rd, result);
            }
            0x33 => {
                let a = self.regs[rs1 as usize];
                let b = self.regs[rs2 as usize];
                let shamt = (b & if width == 64 { 0x3f } else { 0x1f }) as u32;
                let result = match f7 {
                    0 => match f3 {
                        0 => a.wrapping_add(b),
                        1 => a << shamt,
                        2 => u64::from(sign_extend_width(a, width) < sign_extend_width(b, width)),
                        3 => u64::from(a < b),
                        4 => a ^ b,
                        5 => a >> shamt,
                        6 => a | b,
                        7 => a & b,
                        _ => panic!("unknown ALU"),
                    },
                    0x20 => match f3 {
                        0 => a.wrapping_sub(b),
                        5 => (sign_extend_width(a, width) >> shamt) as u64,
                        _ => panic!("unknown ALU"),
                    },
                    1 => mul_div(width, f3, a, b),
                    _ => panic!("unknown R-type"),
                };
                (rd_index, value) = self.write_back(rd, result);
            }
            0x3b => {
                assert_eq!(width, 64);
                let a = self.regs[rs1 as usize] as u32;
                let b = self.regs[rs2 as usize] as u32;
                let shamt = b & 0x1f;
                let result = match f7 {
                    0 => match f3 {
                        0 => sext32(a.wrapping_add(b)),
                        1 => sext32(a << shamt),
                        5 => sext32(a >> shamt),
                        _ => panic!("unknown word ALU"),
                    },
                    0x20 => match f3 {
                        0 => sext32(a.wrapping_sub(b)),
                        5 => sext32(((a as i32) >> shamt) as u32),
                        _ => panic!("unknown word ALU"),
                    },
                    1 => match f3 {
                        0 => sext32(a.wrapping_mul(b)),
                        4 => sext32(divw(a, b)),
                        5 => sext32(divuw(a, b)),
                        6 => sext32(remw(a, b)),
                        7 => sext32(remuw(a, b)),
                        _ => panic!("unknown word M"),
                    },
                    _ => panic!("unknown word R-type"),
                };
                (rd_index, value) = self.write_back(rd, result);
            }
            0x0f => {}
            0x73 => {
                if inst == 0x0010_0073 {
                    stop = true;
                } else {
                    assert!(
                        matches!(f3, 1..=3 | 5..=7),
                        "unsupported system instruction"
                    );
                    let csr = (inst >> 20) & 0xfff;
                    let old = self.read_csr(csr);
                    let source = if f3 >= 5 {
                        u64::from(rs1)
                    } else {
                        self.regs[rs1 as usize]
                    };
                    let next = match f3 & 3 {
                        1 => source,
                        2 => old | source,
                        3 => old & !source,
                        _ => unreachable!(),
                    };
                    if f3 & 3 == 1 || source != 0 {
                        self.write_csr(csr, next);
                    }
                    (rd_index, value) = self.write_back(rd, old);
                }
            }
            _ => panic!("unsupported instruction {inst:#010x} at {:#x}", self.pc),
        }

        Step {
            next_pc: next,
            rd_index,
            value: value & mask,
            stop,
        }
    }
}

fn reference(words: &[u32], xlen: Xlen) -> Vec<Expected> {
    let mut model = Model::new(words, xlen.width());
    let mut trace = Vec::new();
    for _ in 0..MAX_CYCLES {
        let idx = model.index(model.pc, 4);
        let inst = u32::from_le_bytes(model.mem[idx..idx + 4].try_into().unwrap());
        let step = model.step(inst);
        trace.push(Expected {
            next_pc: step.next_pc,
            rd: step.rd_index,
            value: step.value,
        });
        if step.stop {
            return trace;
        }
        model.pc = step.next_pc;
    }
    panic!("reference program did not reach ebreak");
}

fn testbench(xlen: Xlen, has_m: bool, words: &[u32], expected: &[Expected]) -> String {
    let mut program_body = String::new();
    for (i, word) in words.iter().enumerate() {
        writeln!(program_body, "    prog_word({}, 32'h{word:08x});", i * 4).unwrap();
    }
    let mut expected_body = String::new();
    for (i, entry) in expected.iter().enumerate() {
        writeln!(
            expected_body,
            "    expect_entry({i}, 64'h{:016x}, 5'd{}, 64'h{:016x});",
            entry.next_pc, entry.rd, entry.value
        )
        .unwrap();
    }
    TB.replace("XLEN_VALUE", &xlen.width().to_string())
        .replace("EXPECTED_VALUE", &expected.len().to_string())
        .replace("HAS_M_VALUE", if has_m { "1" } else { "0" })
        .replace("MAX_CYCLES_VALUE", &MAX_CYCLES.to_string())
        .replace("DUT_NAME", NzeaCore::NAME)
        .replace("PROGRAM_WORDS", &program_body)
        .replace("EXPECTED_ENTRIES", &expected_body)
}

const TB: &str = r#"`timescale 1ns/1ps
module tb;
  localparam integer XLEN = XLEN_VALUE;
  localparam integer EXPECTED = EXPECTED_VALUE;
  localparam integer HAS_M = HAS_M_VALUE;
  localparam integer MEM_BYTES = 65536;
  localparam integer QDEPTH = 64;
  localparam integer MAX_CYCLES = MAX_CYCLES_VALUE;

  reg clock, reset;
  reg [31:0] irq;
  wire reset_n;
  wire ibus_req_ready;
  wire ibus_req_valid;
  wire [XLEN-1:0] ibus_req_bits_addr;
  wire [3:0] ibus_req_bits_user;
  wire ibus_req_bits_id;
  wire ibus_resp_ready;
  reg ibus_resp_valid;
  reg [XLEN-1:0] ibus_resp_bits_data;
  reg [3:0] ibus_resp_bits_user;
  reg ibus_resp_bits_id;
  wire dbus_req_ready;
  wire dbus_req_valid;
  wire [XLEN-1:0] dbus_req_bits_addr;
  wire [XLEN-1:0] dbus_req_bits_wdata;
  wire dbus_req_bits_wen;
  wire [XLEN/8-1:0] dbus_req_bits_wstrb;
  wire [5:0] dbus_req_bits_user;
  wire dbus_req_bits_id;
  wire dbus_resp_ready;
  wire dbus_resp_valid;
  wire [XLEN-1:0] dbus_resp_bits_data;
  wire [5:0] dbus_resp_bits_user;
  wire dbus_resp_bits_id;
  wire commit_msg_valid;
  wire [XLEN-1:0] commit_msg_bits_next_pc;
  wire [4:0] commit_msg_bits_rd_index;
  wire [XLEN-1:0] commit_msg_bits_rd_value;
  wire commit_msg_bits_is_mmio;
  wire commit_msg_bits_csr_valid;
  wire [11:0] commit_msg_bits_csr_addr;
  wire [XLEN-1:0] commit_msg_bits_csr_data;

  reg [7:0] mem [0:MEM_BYTES-1];
  reg [63:0] exp_pc [0:EXPECTED-1];
  reg [4:0] exp_rd [0:EXPECTED-1];
  reg [63:0] exp_val [0:EXPECTED-1];

  reg [XLEN-1:0] q_data [0:QDEPTH-1];
  reg [5:0] q_user [0:QDEPTH-1];
  reg q_id [0:QDEPTH-1];
  integer q_due [0:QDEPTH-1];
  integer q_head, q_tail, q_count;
  integer cycle_count;
  reg [15:0] lfsr;
  integer commit_count;
  integer i, b, byte_idx;

  DUT_NAME dut (.*);

  always @(posedge clock) if (!reset && dut.core.front.ifu.out_valid === 1'bx)
    $fatal(1, "unknown fetch valid at cycle %0d", cycle_count);

  assign reset_n = !reset;
  assign ibus_req_ready = !reset && !ibus_resp_valid;
  assign dbus_resp_valid = (q_count > 0) && (cycle_count >= q_due[q_head]);
  assign dbus_resp_bits_data = dbus_resp_valid ? q_data[q_head] : {XLEN{1'b0}};
  assign dbus_resp_bits_user = dbus_resp_valid ? q_user[q_head] : 6'h00;
  assign dbus_resp_bits_id = dbus_resp_valid ? q_id[q_head] : 1'b0;
  assign dbus_req_ready = !reset && (q_count < QDEPTH - 1) &&
                          (lfsr[0] | lfsr[4] | lfsr[8]);

  always #5 clock = ~clock;

  function automatic [XLEN-1:0] read_bus(input [XLEN-1:0] addr);
    integer k;
    integer idx;
    begin
      idx = addr[15:0];
      read_bus = {XLEN{1'b0}};
      for (k = 0; k < XLEN / 8; k = k + 1)
        read_bus[k*8 +: 8] = mem[idx + k];
    end
  endfunction

  task automatic prog_word(input integer off, input [31:0] data);
    begin
      mem[off] = data[7:0];
      mem[off + 1] = data[15:8];
      mem[off + 2] = data[23:16];
      mem[off + 3] = data[31:24];
    end
  endtask

  task automatic expect_entry(input integer idx, input [63:0] npc, input [4:0] rd,
                              input [63:0] val);
    begin
      exp_pc[idx] = npc;
      exp_rd[idx] = rd;
      exp_val[idx] = val;
    end
  endtask

  always @(posedge clock) begin
    if (reset) begin
      ibus_resp_valid <= 1'b0;
    end else begin
      if (ibus_resp_valid && ibus_resp_ready)
        ibus_resp_valid <= 1'b0;
      if (ibus_req_valid && ibus_req_ready) begin
        ibus_resp_valid <= 1'b1;
        ibus_resp_bits_data <= read_bus(ibus_req_bits_addr);
        ibus_resp_bits_user <= ibus_req_bits_user;
        ibus_resp_bits_id <= ibus_req_bits_id;
      end
    end
  end

  always @(posedge clock) begin
    if (reset) begin
      q_head <= 0;
      q_tail <= 0;
      q_count <= 0;
      cycle_count <= 0;
      lfsr <= 16'hACE1;
    end else begin
      cycle_count <= cycle_count + 1;
      lfsr <= {lfsr[14:0], lfsr[15] ^ lfsr[13] ^ lfsr[12] ^ lfsr[10]};
      if (dbus_req_valid && dbus_req_ready) begin
        byte_idx = dbus_req_bits_addr[15:0];
        if (dbus_req_bits_wen) begin
          for (b = 0; b < XLEN / 8; b = b + 1)
            if (dbus_req_bits_wstrb[b])
              mem[byte_idx + b] <= dbus_req_bits_wdata[b*8 +: 8];
        end
        q_data[q_tail] <= dbus_req_bits_wen ? {XLEN{1'b0}} : read_bus(dbus_req_bits_addr);
        q_user[q_tail] <= dbus_req_bits_user;
        q_id[q_tail] <= dbus_req_bits_id;
        q_due[q_tail] <= cycle_count + 1 + lfsr[1:0];
        q_tail <= (q_tail == QDEPTH - 1) ? 0 : q_tail + 1;
      end
      if (dbus_resp_valid && dbus_resp_ready) begin
        q_head <= (q_head == QDEPTH - 1) ? 0 : q_head + 1;
        if (!(dbus_req_valid && dbus_req_ready))
          q_count <= q_count - 1;
      end else if (dbus_req_valid && dbus_req_ready) begin
        q_count <= q_count + 1;
      end
    end
  end

  always @(posedge clock) begin
    if (reset) begin
      commit_count = 0;
    end else if (commit_msg_valid) begin
      if (commit_count >= EXPECTED) begin
        $display("FAIL extra commit %0d pc=%h rd=%0d val=%h", commit_count,
                 commit_msg_bits_next_pc, commit_msg_bits_rd_index,
                 commit_msg_bits_rd_value);
        $fatal(1);
      end
      if (commit_msg_bits_next_pc !== exp_pc[commit_count] ||
          commit_msg_bits_rd_index !== exp_rd[commit_count] ||
          (exp_rd[commit_count] != 5'd0 &&
           commit_msg_bits_rd_value !== exp_val[commit_count])) begin
        $display("FAIL commit %0d got pc=%h rd=%0d val=%h exp pc=%h rd=%0d val=%h",
                 commit_count, commit_msg_bits_next_pc, commit_msg_bits_rd_index,
                 commit_msg_bits_rd_value, exp_pc[commit_count],
                 exp_rd[commit_count], exp_val[commit_count]);
        $fatal(1);
      end
      commit_count = commit_count + 1;
    end
  end

  initial begin
    clock = 1'b0;
    reset = 1'b1;
    irq = 32'h0;
    ibus_resp_valid = 1'b0;
    ibus_resp_bits_data = {XLEN{1'b0}};
    ibus_resp_bits_user = 4'h0;
    ibus_resp_bits_id = 1'b0;
    q_head = 0;
    q_tail = 0;
    q_count = 0;
    cycle_count = 0;
    lfsr = 16'hACE1;
    commit_count = 0;
    for (i = 0; i < MEM_BYTES; i = i + 1)
      mem[i] = 8'h00;
PROGRAM_WORDS
EXPECTED_ENTRIES
    repeat (5) @(posedge clock);
    #1 reset = 1'b0;
    i = 0;
    while (commit_count < EXPECTED && i < MAX_CYCLES) begin
      @(posedge clock);
      #1;
      i = i + 1;
    end
    if (commit_count != EXPECTED) begin
      $display("FAIL timeout commits=%0d expected=%0d", commit_count, EXPECTED);
      $fatal(1);
    end
    $display("BEHAVIOR_PASS NzeaCore RV%0d M=%0d commits=%0d", XLEN, HAS_M,
             commit_count);
    $finish;
  end
endmodule
"#;
