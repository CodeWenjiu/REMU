// C++ glue for Verilated models: C API so Rust can create/drive the simulator.
// Built per (target, isa) combination; define COSIM_MODEL_TYPE, COSIM_MODEL_KEY,
// COSIM_MODEL_H and COSIM_XLEN before compiling.
#include "verilated.h"
#include "verilated_fst_c.h"
#include "verilated_vpi.h"

#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <memory>
#include <string>

#ifndef COSIM_MODEL_TYPE
#error "Define COSIM_MODEL_TYPE to the Verilator class (e.g. -DCOSIM_MODEL_TYPE=VTop_core_riscv32i)"
#endif
#ifndef COSIM_MODEL_KEY
#error "Define COSIM_MODEL_KEY to the model key string (e.g. -DCOSIM_MODEL_KEY=\\\"core:riscv32i\\\")"
#endif
#ifndef COSIM_MODEL_H
#error "Define COSIM_MODEL_H to the header filename (e.g. -DCOSIM_MODEL_H=\"VTop_core_riscv32i.h\")"
#endif
#ifndef COSIM_XLEN
#error "Define COSIM_XLEN to the model's XLEN (32 or 64)"
#endif
#if COSIM_XLEN != 32 && COSIM_XLEN != 64
#error "COSIM_XLEN must be 32 or 64"
#endif
#include COSIM_MODEL_H

struct Cosim {
    COSIM_MODEL_TYPE model;
    std::unique_ptr<VerilatedFstC> trace;
    uint64_t time = 0;
};

extern "C" {

Cosim* cosim_create(const char* key) {
    if (!key || std::strcmp(key, COSIM_MODEL_KEY) != 0) {
        return nullptr;
    }
    Verilated::traceEverOn(true);
    return new Cosim();
}

void cosim_set_reset(Cosim* sim, int val) {
    sim->model.reset = val;
}

void cosim_eval(Cosim* sim, int clock) {
    sim->model.clock = clock;
    sim->model.eval();
}

void cosim_trace_open(Cosim* sim, const char* filename) {
    if (sim->trace) {
        return;
    }
    sim->trace = std::make_unique<VerilatedFstC>();
    sim->model.contextp()->trace(sim->trace.get(), 99, 0);
    sim->trace->open(filename ? filename : "trace.fst");
    sim->trace->dumpvars(0, "");
    sim->time = 0;
}

void cosim_trace_dump(Cosim* sim) {
    if (sim->trace) {
        sim->trace->dump(sim->time++);
    }
}

void cosim_trace_close(Cosim* sim) {
    if (sim->trace) {
        sim->trace->close();
        sim->trace.reset();
    }
}

void cosim_destroy(Cosim* sim) {
    cosim_trace_close(sim);
    delete sim;
}

// ---------------------------------------------------------------------------
// VPI signal query
// ---------------------------------------------------------------------------

// Callback invoked for each stat_* counter: leaf name (NUL-terminated), the raw
// VPI words (`lo` first) and the signal's actual width in bits. Assembling the
// words into a u64 is left to the consumer, where it can be unit-tested.
typedef void (*cosim_stat_callback)(const char* name, uint32_t lo, uint32_t hi, uint32_t width,
                                   void* userdata);

// Read a counter's raw words at its actual width. Verilator quirk: the first
// vpi_get_value after a scan returns 0, so read twice. Registers up to 32 bits
// use the plain integer form; wider ones (up to 64 bits) are read as bit
// vectors (least-significant word first).
static void read_stat_value(vpiHandle h, int width, uint32_t* lo, uint32_t* hi) {
    s_vpi_value val;
    *lo = 0;
    *hi = 0;
    if (width <= 32) {
        val.format = vpiIntVal;
        vpi_get_value(h, &val);  // Verilator quirk: first read returns 0
        vpi_get_value(h, &val);
        *lo = static_cast<uint32_t>(val.value.integer);
    } else {
        val.format = vpiVectorVal;
        vpi_get_value(h, &val);  // Verilator quirk: first read returns 0
        vpi_get_value(h, &val);
        if (val.value.vector) {
            *lo = static_cast<uint32_t>(val.value.vector[0].aval);
            *hi = static_cast<uint32_t>(val.value.vector[1].aval);
        }
    }
}

// Recursively walk module hierarchy, invoking cb for every reg whose leaf name
// starts with "stat_". Returns the number of signals visited in this scope.
// Handles from vpi_scan are managed by Verilator — never vpi_free_object them.
static int collect_stat_signals(vpiHandle scope, cosim_stat_callback cb, void* userdata) {
    int count = 0;
    vpiHandle regs = vpi_iterate(vpiReg, scope);
    if (regs) {
        for (vpiHandle reg = vpi_scan(regs); reg; reg = vpi_scan(regs)) {
            const char* nm = vpi_get_str(vpiName, reg);
            if (!nm || std::strncmp(nm, "stat_", 5) != 0) {
                continue;
            }
            const int width = vpi_get(vpiSize, reg);
            uint32_t lo = 0;
            uint32_t hi = 0;
            const char* full = vpi_get_str(vpiFullName, reg);
            vpiHandle h =
                full ? vpi_handle_by_name(const_cast<char*>(full), nullptr) : nullptr;
            if (h) {
                read_stat_value(h, width, &lo, &hi);
            }
            cb(nm, lo, hi, static_cast<uint32_t>(width), userdata);
            count++;
        }
    }
    vpiHandle mods = vpi_iterate(vpiModule, scope);
    if (mods) {
        for (vpiHandle sub = vpi_scan(mods); sub; sub = vpi_scan(mods)) {
            count += collect_stat_signals(sub, cb, userdata);
        }
    }
    return count;
}

// Enumerate all stat_* counters, invoking cb for each. Returns the number
// found, or -1 on error (VPI unavailable / bad args). No capacity or name
// length limits: names are NUL-terminated, count is streamed via the callback.
// Caller must be paused (after continue/step) so values are stable.
int cosim_iter_stats(void* sim, cosim_stat_callback cb, void* userdata) {
    if (!sim || !cb) {
        return -1;
    }
    vpiHandle tops = vpi_iterate(vpiModule, nullptr);
    if (!tops) {
        std::fprintf(stderr, "cosim_iter_stats: VPI unavailable (is --vpi enabled?)\n");
        return -1;
    }
    int count = 0;
    for (vpiHandle top = vpi_scan(tops); top; top = vpi_scan(tops)) {
        count += collect_stat_signals(top, cb, userdata);
    }
    return count;
}

// ---------------------------------------------------------------------------
// DPI bridges: RTL -> remu
// ---------------------------------------------------------------------------
//
// The RTL's DPI imports (see the generated `*__Dpi.h`) are XLEN-wide: an RV32
// model calls `bus_read(int, int*)`, an RV64 model calls
// `bus_read(long long, long long*)` (CIRCT emits signed `int` / `longint`, and
// `bit` for the 1-bit flags).
//
// Interrupt difftest has two extra channels, both raised by the RTL:
//
//   irq_lines(int bits)            level bitmap of the device-driven lines
//   trap_state(mepc, mcause, mstatus, bit is_mret)
//                                  trap CSRs, in the cycle of the commit that
//                                  takes the trap (is_mret = 0) or of the
//                                  mret (is_mret = 1)
//
// `irq_lines` must stay current (raise it on change or every clock), because
// the reference model is fed one instruction at a time. `trap_state` must
// share the clock with its commit: the adapter pairs the two to align the
// RTL's trap-at-retirement boundary with the ref's poll-before-instruction
// boundary.
//
// The host injects this callback table right after `dlopen`; the shared object
// therefore has no undefined host symbols and needs no `--dynamic-list` (or
// `-rdynamic`) in the final executable. The stubs keep a model that runs before
// injection from calling through null pointers.

struct CosimDpiOps {
    void (*read32)(uint32_t addr, uint32_t* rdata);
    void (*write32)(uint32_t addr, uint32_t wdata, uint32_t wstrb);
    void (*commit32)(uint32_t next_pc, uint8_t csr_valid, uint32_t csr_addr,
                     uint32_t csr_data, uint32_t gpr_addr, uint32_t gpr_data,
                     uint8_t is_mmio);
    void (*read64)(uint64_t addr, uint64_t* rdata);
    void (*write64)(uint64_t addr, uint64_t wdata, uint32_t wstrb);
    void (*commit64)(uint64_t next_pc, uint8_t csr_valid, uint32_t csr_addr,
                     uint64_t csr_data, uint32_t gpr_addr, uint64_t gpr_data,
                     uint8_t is_mmio);
    void (*irq_lines)(uint32_t bits);
    void (*trap32)(uint32_t mepc, uint32_t mcause, uint32_t mstatus, uint8_t is_mret);
    void (*fp_trace)(uint32_t, uint32_t, uint32_t, uint32_t);
    void (*trap64)(uint64_t mepc, uint64_t mcause, uint64_t mstatus, uint8_t is_mret);
};

static void dpi_no_read32(uint32_t, uint32_t* rdata) { *rdata = 0; }
static void dpi_no_write32(uint32_t, uint32_t, uint32_t) {}
static void dpi_no_commit32(uint32_t, uint8_t, uint32_t, uint32_t, uint32_t,
                            uint32_t, uint8_t) {}
static void dpi_no_read64(uint64_t, uint64_t* rdata) { *rdata = 0; }
static void dpi_no_write64(uint64_t, uint64_t, uint32_t) {}
static void dpi_no_commit64(uint64_t, uint8_t, uint32_t, uint64_t, uint32_t,
                            uint64_t, uint8_t) {}
static void dpi_no_irq_lines(uint32_t) {}
static void dpi_no_trap32(uint32_t, uint32_t, uint32_t, uint8_t) {}
static void dpi_no_fp(uint32_t, uint32_t, uint32_t, uint32_t) {}
static void dpi_no_trap64(uint64_t, uint64_t, uint64_t, uint8_t) {}

static CosimDpiOps g_dpi = {
    dpi_no_read32, dpi_no_write32, dpi_no_commit32,
    dpi_no_read64, dpi_no_write64, dpi_no_commit64,
    dpi_no_irq_lines, dpi_no_trap32, dpi_no_fp, dpi_no_trap64,
};

extern "C" void remu_fp_trace(int pc, int inst, int meta, int data) {
    g_dpi.fp_trace(pc, inst, meta, data);
}

extern "C" void cosim_set_dpi_ops(const CosimDpiOps* ops) {
    if (ops) {
        g_dpi = *ops;
    }
}

#if COSIM_XLEN == 64

extern "C" void bus_read(long long addr, long long* rdata) {
    g_dpi.read64(static_cast<uint64_t>(addr), reinterpret_cast<uint64_t*>(rdata));
}

extern "C" void bus_write(long long addr, long long wdata, int wstrb) {
    g_dpi.write64(static_cast<uint64_t>(addr), static_cast<uint64_t>(wdata),
                  static_cast<uint32_t>(wstrb));
}

extern "C" void commit_trace(long long next_pc, unsigned char csr_valid, int csr_addr,
                             long long csr_data, int gpr_addr, long long gpr_data,
                             unsigned char is_mmio) {
    g_dpi.commit64(static_cast<uint64_t>(next_pc), csr_valid,
                   static_cast<uint32_t>(csr_addr), static_cast<uint64_t>(csr_data),
                   static_cast<uint32_t>(gpr_addr), static_cast<uint64_t>(gpr_data),
                   is_mmio);
}

extern "C" void irq_lines(int bits) {
    g_dpi.irq_lines(static_cast<uint32_t>(bits));
}

extern "C" void trap_state(long long mepc, long long mcause, long long mstatus,
                           unsigned char is_mret) {
    g_dpi.trap64(static_cast<uint64_t>(mepc), static_cast<uint64_t>(mcause),
                 static_cast<uint64_t>(mstatus), is_mret);
}

#else

extern "C" void bus_read(int addr, int* rdata) {
    g_dpi.read32(static_cast<uint32_t>(addr), reinterpret_cast<uint32_t*>(rdata));
}

extern "C" void bus_write(int addr, int wdata, int wstrb) {
    g_dpi.write32(static_cast<uint32_t>(addr), static_cast<uint32_t>(wdata),
                  static_cast<uint32_t>(wstrb));
}

extern "C" void commit_trace(int next_pc, unsigned char csr_valid, int csr_addr, int csr_data,
                             int gpr_addr, int gpr_data, unsigned char is_mmio) {
    g_dpi.commit32(static_cast<uint32_t>(next_pc), csr_valid,
                   static_cast<uint32_t>(csr_addr), static_cast<uint32_t>(csr_data),
                   static_cast<uint32_t>(gpr_addr), static_cast<uint32_t>(gpr_data),
                   is_mmio);
}

extern "C" void irq_lines(int bits) {
    g_dpi.irq_lines(static_cast<uint32_t>(bits));
}

extern "C" void trap_state(int mepc, int mcause, int mstatus, unsigned char is_mret) {
    g_dpi.trap32(static_cast<uint32_t>(mepc), static_cast<uint32_t>(mcause),
                 static_cast<uint32_t>(mstatus), is_mret);
}

#endif

} // extern "C"
