use std::fmt::Write as _;

use nzea::Generator;
use rtl_cache::{CacheAccess, CacheConfig, Replacement, WritePolicy};
use rtl_core::{CoreConfig, Xlen};
use rtl_sim::{SimTile, tile_dpi_sources};

const BASE: u64 = 0x8000_0000;
const DATA_OFFSET: i32 = 0x400;

fn cache(access: CacheAccess) -> CacheConfig {
    CacheConfig {
        sets: 64,
        ways: 4,
        line_bytes: 16,
        replacement: Replacement::Plru,
        access,
    }
}

fn tile(cached: bool, tcm: bool) -> SimTile {
    SimTile {
        core: CoreConfig {
            isa: rtl_core::Isa {
                has_m: true,
                ..rtl_core::Isa::i(Xlen::Rv32)
            },
            reset_pc: BASE,
            policy: rtl_core::CorePolicy::BASELINE,
        },
        clock_hz: 50_000_000,
        icache: cached.then(|| cache(CacheAccess::ReadOnly)),
        dcache: cached.then(|| cache(CacheAccess::ReadWrite(WritePolicy::WriteThrough))),
        tcm,
    }
}

#[test]
fn sim_tile_lowers_platform_devices_and_shares_dpi_symbols() {
    let design = tile(true, true).elaborate();
    assert!(design.verify());
    let dir = nzea_test::lower(&design, SimTile::NAME);
    let rtl = std::fs::read_to_string(dir.path().join("design.sv")).unwrap();
    let header = &rtl[rtl.find("module NzeaTile").unwrap()..];
    let header = &header[..header.find("\n);").unwrap()];
    assert!(header.contains("input clock"));
    assert!(header.contains("reset"));
    for absent in [
        "ibus",
        "dbus",
        "commit_msg",
        "irq",
        "finisher",
        "clint",
        "uart16550",
        "time_reset",
    ] {
        assert!(!header.contains(absent), "top exposes {absent}:\n{header}");
    }
    for present in [
        "module Core(",
        "module LiteBusCrossbar(",
        "module ICache(",
        "module DCache(",
        "module LiteBusUserWiden(",
        "module Debugger(",
        "module BenchTimer(",
        "module Clint(",
        "module Uart(",
        "module RamFabricSlave(",
        "module SifiveTestFinisher(",
        "module PeripheralBridge(",
        "module I2cMaster_",
        "module I2cMaster_arm_",
        "module I2cMaster_scan_",
        "module I2cMaster_motion_",
        "module LocalRam_32_32768(",
        "module LocalRam_32_16384(",
        "module BusDpiDevice(",
        "module LiteBusDelay_latency12(",
        "module LiteBusDelay_latency2(",
        "module UartTxBridge(",
        "NzeaDpiBusRead dpiRead",
        "NzeaDpiBusWrite dpiWrite",
        "NzeaDpiCommitTrace dpiCommitTrace",
        "NzeaDpiIrqLines dpiIrqLines",
        "NzeaDpiTrapState dpiTrapState",
        "NzeaDpiI2cRead dpiRead",
    ] {
        assert!(rtl.contains(present), "missing {present}");
    }
    let mlir = design.mlir();
    assert_eq!(mlir.matches("firrtl.extmodule").count(), 6);
    for symbol in [
        "NzeaDpiBusRead",
        "NzeaDpiBusWrite",
        "NzeaDpiCommitTrace",
        "NzeaDpiIrqLines",
        "NzeaDpiTrapState",
        "NzeaDpiI2cRead",
    ] {
        assert!(
            mlir.contains(symbol),
            "extmodule {symbol} missing from MLIR"
        );
    }
    for width in [32, 64] {
        let files = tile_dpi_sources(width);
        assert_eq!(
            files
                .iter()
                .filter(|(name, _)| *name == "NzeaDpiI2cRead.sv")
                .count(),
            usize::from(width == 32)
        );
    }
}

#[test]
fn sim_tile_lowers_rv64_without_cache() {
    let sim = SimTile {
        core: CoreConfig {
            isa: rtl_core::Isa {
                has_m: true,
                ..rtl_core::Isa::i(Xlen::Rv64)
            },
            reset_pc: BASE,
            policy: rtl_core::CorePolicy::BASELINE,
        },
        clock_hz: 50_000_000,
        icache: None,
        dcache: None,
        tcm: false,
    };
    let design = sim.elaborate();
    assert!(design.verify());
    let dir = nzea_test::lower(&design, SimTile::NAME);
    let rtl = std::fs::read_to_string(dir.path().join("design.sv")).unwrap();
    for present in [
        "module NzeaTile(",
        "module Core(",
        "module BenchTimer(",
        "module Clint(",
        "module Debugger(",
        "NzeaDpiBusRead dpiRead",
        "NzeaDpiBusWrite dpiWrite",
        "NzeaDpiCommitTrace dpiCommitTrace",
    ] {
        assert!(rtl.contains(present), "missing {present}");
    }
}

#[test]
fn sim_tile_runs_with_verilator_dpi() {
    for cached in [false, true] {
        let design = tile(cached, false).elaborate();
        assert!(design.verify());
        let dir = nzea_test::lower(&design, SimTile::NAME);
        let program = program();
        let dpi_files = tile_dpi_sources(32);
        for (name, source) in &dpi_files {
            std::fs::write(dir.path().join(name), source).unwrap();
        }
        std::fs::write(dir.path().join("harness.cpp"), harness(&program)).unwrap();
        let mut sources = vec!["design.sv".to_string()];
        sources.extend(dpi_files.iter().map(|(name, _)| name.to_string()));
        sources.push("harness.cpp".to_string());
        let mut args = vec![
            "--cc",
            "--build",
            "--exe",
            "--top-module",
            "NzeaTile",
            "--prefix",
            "VNzeaTile",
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
        u_type(0x10000, 6, 0x37),
        addi(7, 0, 0x41),
        sw(7, 6, 0),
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
        u_type(0x8a000, 17, 0x37),
        sw(9, 17, 0),
        lw(19, 17, 0),
        lw(20, 17, 0x68),
        u_type(0x2000, 3, 0x37),
        u_type(0x100, 8, 0x37),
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
        sw(13, 8, 0),
        0x3020_0073,
    ]);

    Program {
        words,
        handler_addr: BASE + handler_index as u64 * 4,
    }
}

fn harness(program: &Program) -> String {
    let mut prog = String::new();
    for (i, word) in program.words.iter().enumerate() {
        writeln!(
            prog,
            "    mem[{i}*4+0]={}; mem[{i}*4+1]={}; mem[{i}*4+2]={}; mem[{i}*4+3]={};",
            *word & 0xff,
            (word >> 8) & 0xff,
            (word >> 16) & 0xff,
            (word >> 24) & 0xff,
        )
        .unwrap();
    }
    let _ = DATA_OFFSET;
    HARNESS
        .replace(
            "@HANDLER_ADDR@",
            &format!("0x{:x}ULL", program.handler_addr),
        )
        .replace("@PROGRAM@", prog.trim_end())
}

const HARNESS: &str = r#"#include "VNzeaTile.h"
#include "verilated.h"
#include <cstdint>
#include <cstdio>
#include <cstdlib>

using Word = int;
static constexpr uint64_t MEM_BASE = 0x80000000ULL;
static constexpr size_t MEM_BYTES = 1 << 16;
static constexpr uint64_t WORD_MASK = 0xffffffffULL;
static uint8_t mem[MEM_BYTES];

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
static bool finished = false;
static uint32_t finish_value = 0;
static bool saw_uart = false;
static uint32_t uart_value = 0;
static bool saw_i2c_write = false;
static bool saw_i2c_read = false;
static bool saw_i2c_load = false;
static bool saw_last_joint = false;
static unsigned i2c_reads = 0;

static inline uint64_t uword(Word value) {
    return static_cast<uint64_t>(static_cast<uint32_t>(value));
}

static inline uint64_t address(Word value) {
    return static_cast<uint64_t>(static_cast<uint32_t>(value)) & WORD_MASK;
}

static void fail(const char* what) {
    std::fprintf(stderr, "FAIL %s\n", what);
    std::exit(1);
}

static bool ram_address(uint64_t addr) {
    return addr >= MEM_BASE && addr + 4 <= MEM_BASE + MEM_BYTES;
}

static bool hardware_window(uint64_t addr) {
    return (addr >= 0x00200000ULL && addr < 0x00200020ULL) ||
           (addr >= 0x02000000ULL && addr < 0x0200c000ULL);
}

extern "C" void bus_read(Word addr_w, Word* rdata) {
    uint64_t addr = address(addr_w);
    if (hardware_window(addr))
        fail("bus_read reached a hardware window");
    if (addr == 0x8a000000ULL) {
        saw_i2c_read = true;
        ++i2c_reads;
        *rdata = static_cast<Word>(0x5a5a5a5aU);
        return;
    }
    if (addr == 0x8a000068ULL) {
        ++i2c_reads;
        *rdata = static_cast<Word>(0x3f800000U);
        return;
    }
    if (!ram_address(addr))
        fail("bus_read outside RAM");
    size_t off = static_cast<size_t>(addr - MEM_BASE);
    uint32_t value = 0;
    for (unsigned i = 0; i < 4; ++i)
        value |= static_cast<uint32_t>(mem[off + i]) << (8 * i);
    *rdata = static_cast<Word>(value);
}

extern "C" void bus_write(Word addr_w, Word wdata, int wstrb) {
    uint64_t addr = address(addr_w);
    if (hardware_window(addr))
        fail("bus_write reached a hardware window");
    if (addr == 0x00100000ULL) {
        finished = true;
        finish_value = static_cast<uint32_t>(uword(wdata));
        return;
    }
    if (addr == 0x10000000ULL) {
        saw_uart = true;
        uart_value = static_cast<uint32_t>(uword(wdata)) & 0xff;
        if ((static_cast<uint32_t>(wstrb) & 0xffffffffU) != 1)
            fail("unexpected UART strobe");
        return;
    }
    if (addr == 0x8a000000ULL) {
        saw_i2c_write = true;
        if (static_cast<uint32_t>(uword(wdata)) != 0x123U ||
            (static_cast<uint32_t>(wstrb) & 0xfU) != 0xfU)
            fail("I2C DPI write mismatch");
        return;
    }
    if (!ram_address(addr))
        fail("bus_write outside RAM");
    if (addr == 0x80000400ULL && (uword(wdata) & 0xffffffffULL) == 0x123 &&
        (static_cast<uint32_t>(wstrb) & 0xf) == 0xf)
        saw_ram_write = true;
    size_t off = static_cast<size_t>(addr - MEM_BASE);
    for (unsigned i = 0; i < 4; ++i)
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
    if (gpr_addr == 19 && (uword(gpr_data) & 0xffffffffULL) == 0x5a5a5a5aULL) {
        if (!is_mmio) fail("I2C load not marked mmio");
        saw_i2c_load = true;
    }
    if (gpr_addr == 20 && uword(gpr_data) == 0x3f800000ULL) {
        if (!is_mmio) fail("last joint not marked mmio");
        saw_last_joint = true;
    }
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
    if (uword(mcause) != 0x80000007ULL)
        fail("wrong trap cause");
    if (uword(mepc) < 0x80000000ULL || uword(mepc) >= @HANDLER_ADDR@ ||
        (uword(mepc) & 3) != 0)
        fail("wrong trap pc");
    saw_trap_irq = true;
}

int main(int argc, char** argv) {
    Verilated::commandArgs(argc, argv);
@PROGRAM@
    VNzeaTile* dut = new VNzeaTile;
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
    for (int cycle = 0; cycle < 100000 && !(finished && saw_uart); ++cycle) {
        dut->clock = 1;
        dut->eval();
        dut->clock = 0;
        dut->eval();
    }
    dut->final();
    delete dut;
    if (!saw_ram_write) fail("no RAM write");
    if (!saw_ram_load) fail("no RAM load commit");
    if (!saw_steps) fail("no timer steps read");
    if (!saw_last) fail("no timer last read");
    if (!saw_mtvec) fail("no mtvec commit");
    if (!saw_marker) fail("no handler marker commit");
    if (!saw_irq_high) fail("no irq_lines high");
    if (!saw_irq_low) fail("no irq_lines low");
    if (!saw_trap_irq) fail("no trap_state interrupt");
    if (!finished) fail("no finisher write");
    if (finish_value != 0x55) fail("wrong finisher value");
    if (!saw_uart) fail("no UART byte");
    if (uart_value != 0x41) fail("wrong UART byte");
    if (!saw_i2c_write) fail("no I2C DPI write");
    if (!saw_i2c_read) fail("no I2C DPI read");
    if (!saw_last_joint) fail("no load from the final arm register");
    if (i2c_reads != 2) fail("each I2C DPI read must be issued exactly once");
    if (!saw_i2c_load) fail("no I2C load commit");
    if (commits == 0) fail("no commits");
    std::printf("BEHAVIOR_PASS sim_tile commits=%u\n", commits);
    return 0;
}
"#;
