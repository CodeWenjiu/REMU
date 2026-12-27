use std::fmt::Write as _;

use nzea::Generator;
use nzea_core::{CoreConfig, Xlen};
use nzea_sim::{SimCore, dpi_sources};

const BASE: u64 = 0x8000_0000;
const DATA_OFFSET: i32 = 0x400;

#[test]
fn dpi_sources_match_the_imported_abi() {
    for width in [32, 64] {
        let files = dpi_sources(width);
        assert_eq!(files.len(), 6);
        let names: Vec<_> = files.iter().map(|(name, _)| *name).collect();
        for expected in [
            "NzeaDpiIbusRead.sv",
            "NzeaDpiBusRead.sv",
            "NzeaDpiBusWrite.sv",
            "NzeaDpiCommitTrace.sv",
            "NzeaDpiIrqLines.sv",
            "NzeaDpiTrapState.sv",
        ] {
            assert!(names.contains(&expected), "missing {expected}");
        }
        let word = if width == 32 { "int" } else { "longint" };
        let msb = width - 1;
        for (name, source) in &files {
            let name = *name;
            assert!(
                !source.contains("@MSB@") && !source.contains("@WORD@"),
                "{name} has an unreplaced placeholder"
            );
            assert!(source.contains(&format!("module {}", name.trim_end_matches(".sv"))));
            assert!(
                source.contains("import \"DPI-C\" context function void"),
                "{name} has no DPI import"
            );
            if matches!(
                name,
                "NzeaDpiIbusRead.sv" | "NzeaDpiBusRead.sv" | "NzeaDpiBusWrite.sv"
            ) {
                assert!(
                    source.contains(&format!("[{msb}:0] addr")),
                    "{name} addr width"
                );
                assert!(
                    source.contains(&format!("input  {word} addr"))
                        || source.contains(&format!("input {word} addr")),
                    "{name} addr type"
                );
            }
            if name == "NzeaDpiBusRead.sv" || name == "NzeaDpiIbusRead.sv" {
                assert!(
                    source.contains(&format!("[{msb}:0] rdata")),
                    "{name} rdata width"
                );
                assert!(
                    source.contains(&format!("output {word} rdata")),
                    "{name} rdata type"
                );
            }
            if name == "NzeaDpiBusWrite.sv" {
                assert!(source.contains(&format!("input {word} wdata")));
                assert!(source.contains("[31:0]") && source.contains("wstrb"));
                assert!(source.contains("input int wstrb"));
            }
            if name == "NzeaDpiCommitTrace.sv" {
                assert!(source.contains(&format!("input {word} next_pc")));
                assert!(source.contains(&format!("input {word} csr_data")));
                assert!(source.contains(&format!("input {word} gpr_data")));
                assert!(source.contains("input int csr_addr"));
                assert!(source.contains("input int gpr_addr"));
                assert!(source.contains(&format!("[{msb}:0] next_pc")));
            }
            if name == "NzeaDpiTrapState.sv" {
                assert!(source.contains(&format!("input {word} mepc")));
                assert!(source.contains(&format!("input {word} mcause")));
                assert!(source.contains(&format!("input {word} mstatus")));
                assert!(source.contains(&format!("[{msb}:0] mepc")));
            }
            if name == "NzeaDpiIrqLines.sv" {
                assert!(source.contains("[31:0] bits"));
                assert!(source.contains("input int bits"));
            }
            if width == 32 {
                assert!(!source.contains("longint"), "{name} uses longint at RV32");
            }
        }
    }
}

#[test]
fn sim_core_lowers_the_bridge_top() {
    for xlen in [Xlen::Rv32, Xlen::Rv64] {
        let config = CoreConfig {
            xlen,
            reset_pc: BASE,
            has_m: true,
            policy: nzea_core::CorePolicy::BASELINE,
            has_c: false,
            has_f: false,
        };
        let design = SimCore::new(config, 100_000_000).elaborate();
        assert!(design.verify());
        let dir = nzea_test::lower(&design, "NzeaCore");
        let rtl = std::fs::read_to_string(dir.path().join("design.sv")).unwrap();
        let header = &rtl[rtl.find("module NzeaCore").unwrap()..];
        let header = &header[..header.find("\n);").unwrap()];
        assert!(header.contains("input clock"));
        assert!(header.contains("reset"));
        for absent in ["ibus", "dbus", "commit_msg", "irq", "fp_trace"] {
            assert!(!header.contains(absent), "top exposes {absent}:\n{header}");
        }
        for present in [
            "IbusDpiDevice ibus",
            "BusDpiDevice dbus",
            "Debugger debugger",
            "BenchTimer timer",
            "Clint clint",
            "Core core",
            "NzeaDpiIbusRead dpiRead",
            "NzeaDpiBusRead dpiRead",
            "NzeaDpiBusWrite dpiWrite",
            "NzeaDpiCommitTrace dpiCommitTrace",
            "NzeaDpiIrqLines dpiIrqLines",
            "NzeaDpiTrapState dpiTrapState",
        ] {
            assert!(rtl.contains(present), "missing {present}");
        }
    }
}

#[test]
fn sim_core_runs_with_dpi_sources() {
    for xlen in [Xlen::Rv32, Xlen::Rv64] {
        let full = xlen == Xlen::Rv32;
        let program = if full { program() } else { bus_program() };
        let config = CoreConfig {
            xlen,
            reset_pc: BASE,
            has_m: false,
            policy: nzea_core::CorePolicy::BASELINE,
            has_c: false,
            has_f: false,
        };
        let design = SimCore::new(config, 100_000_000).elaborate();
        assert!(design.verify());
        let dir = nzea_test::lower(&design, "NzeaCore");
        for (name, source) in dpi_sources(xlen.width()) {
            std::fs::write(dir.path().join(name), source).unwrap();
        }
        std::fs::write(
            dir.path().join("harness.cpp"),
            harness(xlen, &program, full),
        )
        .unwrap();

        let width = xlen.width();
        let mut sources = vec!["design.sv".to_string()];
        sources.extend(
            dpi_sources(width)
                .into_iter()
                .map(|(name, _)| name.to_string()),
        );
        sources.push("harness.cpp".to_string());
        let mut args = vec![
            "--cc",
            "--build",
            "--exe",
            "--top-module",
            "NzeaCore",
            "--prefix",
            "VNzeaCore",
            "--Mdir",
            "obj",
            "-Wno-DECLFILENAME",
            "-o",
            "sim",
            "-CFLAGS",
            "-std=c++17",
        ];
        args.extend(sources.iter().map(String::as_str));
        nzea_test::run("verilator", &args, dir.path());
        let out = nzea_test::run("obj/sim", &[], dir.path());
        assert!(out.contains("BEHAVIOR_PASS"), "missing pass marker:\n{out}");
    }
}

struct Program {
    words: Vec<u32>,
    handler_addr: u64,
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

fn j_type(imm: i32, rd: u32) -> u32 {
    let imm = imm as u32;
    let b20 = (imm >> 20) & 1;
    let b10_1 = (imm >> 1) & 0x3ff;
    let b11 = (imm >> 11) & 1;
    let b19_12 = (imm >> 12) & 0xff;
    (b20 << 31) | (b10_1 << 21) | (b11 << 20) | (b19_12 << 12) | (rd << 7) | 0x6f
}

fn program() -> Program {
    let addi = |rd, rs1, imm| i_type(imm, rs1, 0, rd, 0x13);
    let lw = |rd, rs1, imm| i_type(imm, rs1, 2, rd, 0x03);
    let sw = |rs2, rs1, imm| s_type(imm, rs2, rs1, 2, 0x23);
    let csrrw = |rd, rs1, csr| i_type(csr, rs1, 1, rd, 0x73);
    let csrrs = |rd, rs1, csr| i_type(csr, rs1, 2, rd, 0x73);

    let mut words = vec![
        u_type(0, 31, 0x17),
        u_type(0x200, 2, 0x37),
        addi(1, 0, 1),
        sw(1, 2, 0),
    ];
    for _ in 0..4 {
        words.push(addi(0, 0, 0));
    }
    words.push(sw(1, 2, 4));
    words.push(sw(1, 2, 0));
    for _ in 0..12 {
        words.push(addi(0, 0, 0));
    }
    words.extend([
        sw(1, 2, 4),
        lw(4, 2, 8),
        lw(5, 2, 12),
        addi(9, 0, 0x123),
        sw(9, 31, DATA_OFFSET),
        lw(16, 31, DATA_OFFSET),
        u_type(0x2000, 3, 0x37),
    ]);
    let auipc_index = words.len();
    words.push(u_type(0, 10, 0x17));
    let fixup = words.len();
    words.push(0);
    words.extend([
        csrrw(0, 10, 0x305),
        u_type(4, 15, 0x37),
        r_type(0, 3, 15, 0, 15, 0x33),
        addi(14, 0, -1),
        sw(14, 15, 4),
        sw(14, 15, 0),
        addi(11, 0, 0x80),
        csrrw(0, 11, 0x304),
        addi(12, 0, 8),
        csrrs(0, 12, 0x300),
        sw(0, 15, 0),
        sw(0, 15, 4),
        j_type(0, 0),
    ]);
    let handler_index = words.len();
    let delta = (handler_index as i32 - auipc_index as i32) * 4;
    words[fixup] = addi(10, 10, delta);
    words.extend([
        addi(13, 0, 0x55),
        addi(14, 0, -1),
        sw(14, 15, 4),
        sw(14, 15, 0),
        0x3020_0073,
    ]);

    Program {
        words,
        handler_addr: BASE + handler_index as u64 * 4,
    }
}

fn bus_program() -> Program {
    let addi = |rd, rs1, imm| i_type(imm, rs1, 0, rd, 0x13);
    let sw = |rs2, rs1, imm| s_type(imm, rs2, rs1, 2, 0x23);
    let lw = |rd, rs1, imm| i_type(imm, rs1, 2, rd, 0x03);
    let words = vec![
        u_type(0, 31, 0x17),
        addi(9, 0, 0x123),
        sw(9, 31, DATA_OFFSET),
        lw(16, 31, DATA_OFFSET),
        j_type(0, 0),
    ];
    let handler_addr = BASE + (words.len() as u64 - 1) * 4;
    Program {
        words,
        handler_addr,
    }
}

fn harness(xlen: Xlen, program: &Program, full: bool) -> String {
    let width = xlen.width();
    let word = if width == 32 { "int" } else { "long long" };
    let mut prog = String::new();
    for (i, word) in program.words.iter().enumerate() {
        writeln!(
            prog,
            "  mem[{i}*4+0]={}; mem[{i}*4+1]={}; mem[{i}*4+2]={}; mem[{i}*4+3]={};",
            *word & 0xff,
            (word >> 8) & 0xff,
            (word >> 16) & 0xff,
            (word >> 24) & 0xff,
        )
        .unwrap();
    }
    HARNESS
        .replace("@FULL@", if full { "1" } else { "0" })
        .replace("@XLEN@", &width.to_string())
        .replace("@WORD@", word)
        .replace("@MCAUSE@", &format!("0x{:x}ULL", (1u64 << (width - 1)) | 7))
        .replace(
            "@DATA_ADDR@",
            &format!("0x{:x}ULL", BASE + DATA_OFFSET as u64),
        )
        .replace(
            "@HANDLER_ADDR@",
            &format!("0x{:x}ULL", program.handler_addr),
        )
        .replace("@PROGRAM@", prog.trim_end())
}

const HARNESS: &str = r#"#include "VNzeaCore.h"
#include "verilated.h"
#include <cstdint>
#include <cstdio>
#include <cstdlib>

#ifndef XLEN
#define XLEN @XLEN@
#endif
#ifndef FULL
#define FULL @FULL@
#endif

using Word = @WORD@;
static constexpr uint64_t MEM_BASE = 0x80000000ULL;
static constexpr size_t MEM_BYTES = 1 << 16;
static constexpr uint64_t WORD_MASK = (XLEN == 64) ? ~0ULL : 0xffffffffULL;
static uint8_t mem[MEM_BYTES];

static bool saw_fetch = false;
static bool saw_ram_write = false;
static bool saw_ram_load = false;
static bool saw_steps = false;
static bool saw_last = false;
static bool saw_mtvec = false;
static bool saw_irq_high = false;
static bool saw_irq_low = false;
static bool saw_trap_irq = false;
static bool saw_trap_mret = false;
static bool saw_marker = false;
static unsigned commits = 0;

static inline uint64_t uword(Word value) {
    return static_cast<uint64_t>(value) & WORD_MASK;
}

static inline uint64_t address(Word value) {
    return static_cast<uint64_t>(value) & WORD_MASK;
}

static void fail(const char* what) {
    std::fprintf(stderr, "FAIL %s\n", what);
    std::exit(1);
}

static bool device_window(uint64_t addr) {
    return (addr >= 0x00200000ULL && addr < 0x00200020ULL) ||
           (addr >= 0x02000000ULL && addr < 0x0200c000ULL);
}

extern "C" void bus_read(Word addr_w, Word* rdata) {
    uint64_t addr = address(addr_w);
    if (device_window(addr))
        fail("bus_read reached a hardware window");
    if (addr < MEM_BASE || addr + static_cast<uint64_t>(XLEN / 8) > MEM_BASE + MEM_BYTES)
        fail("bus_read outside RAM");
    if (addr == MEM_BASE)
        saw_fetch = true;
    size_t off = static_cast<size_t>(addr - MEM_BASE);
    uint64_t value = 0;
    for (unsigned i = 0; i < XLEN / 8; ++i)
        value |= static_cast<uint64_t>(mem[off + i]) << (8 * i);
    *rdata = static_cast<Word>(value);
}

extern "C" void bus_write(Word addr_w, Word wdata, int wstrb) {
    uint64_t addr = address(addr_w);
    if (device_window(addr))
        fail("bus_write reached a hardware window");
    if (addr < MEM_BASE || addr + static_cast<uint64_t>(XLEN / 8) > MEM_BASE + MEM_BYTES)
        fail("bus_write outside RAM");
    if (addr == @DATA_ADDR@ && (uword(wdata) & 0xffffffffULL) == 0x123 &&
        (static_cast<uint32_t>(wstrb) & 0xf) == 0xf)
        saw_ram_write = true;
    size_t off = static_cast<size_t>(addr - MEM_BASE);
    for (unsigned i = 0; i < XLEN / 8; ++i)
        if (wstrb & (1 << i))
            mem[off + i] = static_cast<uint8_t>(uword(wdata) >> (8 * i));
}

extern "C" void commit_trace(Word next_pc, unsigned char csr_valid, int csr_addr,
                             Word csr_data, int gpr_addr, Word gpr_data,
                             unsigned char is_mmio) {
    (void)next_pc;
    ++commits;

    if (gpr_addr == 4 && uword(gpr_data) > 0)
        saw_steps = true;
    if (gpr_addr == 5 && uword(gpr_data) > 0)
        saw_last = true;
    if (gpr_addr == 16 && (uword(gpr_data) & 0xffffffffULL) == 0x123) {
        if (is_mmio)
            fail("RAM load marked mmio");
        saw_ram_load = true;
    }
    if (csr_valid && csr_addr == 0x305 && uword(csr_data) == @HANDLER_ADDR@)
        saw_mtvec = true;
    if (gpr_addr == 13 && (uword(gpr_data) & 0xffffffffULL) == 0x55)
        saw_marker = true;
}

extern "C" void irq_lines(int bits) {
    if (bits == 0x80)
        saw_irq_high = true;
    else if (bits == 0)
        saw_irq_low = true;
    else
        fail("unexpected irq_lines value");
}

extern "C" void trap_state(Word mepc, Word mcause, Word mstatus,
                           unsigned char is_mret) {
    (void)mstatus;
    if (is_mret) {
        saw_trap_mret = true;
        return;
    }
    if (uword(mcause) != @MCAUSE@)
        fail("wrong trap cause");
    if (uword(mepc) < 0x80000000ULL || uword(mepc) >= @HANDLER_ADDR@ ||
        (uword(mepc) & 3) != 0)
        fail("wrong trap pc");
    saw_trap_irq = true;
}

int main(int argc, char** argv) {
    Verilated::commandArgs(argc, argv);
@PROGRAM@
    VNzeaCore* dut = new VNzeaCore;
    dut->clock = 0;
    dut->reset = 1;
    dut->eval();
    for (int i = 0; i < 5; ++i) {
        dut->clock = 1;
        dut->eval();
        dut->clock = 0;
        dut->eval();
    }
    dut->reset = 0;
    dut->eval();
    for (int cycle = 0; cycle < 2000; ++cycle) {
        dut->clock = 1;
        dut->eval();
        dut->clock = 0;
        dut->eval();
    }
    dut->final();
    delete dut;
    if (!saw_fetch) fail("no instruction fetch");
    if (!saw_ram_write) fail("no RAM write");
    if (!saw_ram_load) fail("no RAM load commit");
    if (commits == 0) fail("no commits");
#if FULL
    if (!saw_steps) fail("no timer steps read");
    if (!saw_last) fail("no timer last read");
    if (!saw_mtvec) fail("no mtvec commit");
    if (!saw_marker) fail("no handler marker commit");
    if (!saw_irq_high) fail("no irq_lines high");
    if (!saw_irq_low) fail("no irq_lines low");
    if (!saw_trap_irq) fail("no trap_state interrupt");
    if (!saw_trap_mret) fail("no trap_state mret");
#endif
    std::printf("BEHAVIOR_PASS sim commits=%u\n", commits);
    return 0;
}
"#;
