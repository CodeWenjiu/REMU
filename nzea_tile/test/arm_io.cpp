#include "VNzeaTile.h"
#include "VNzeaTile__Dpi.h"
#include "VNzeaTile___024root.h"
#include <array>
#include <cstdio>
#include <cstdlib>
#include <fstream>

constexpr unsigned arm = 0x8a000000, scan = 0x8b000020, motion = 0x8c000000;
constexpr int period = 800000;
static std::array<unsigned, 4096> ram;
static int cycle, points, start, sample, last_sample, received, consume, output, irq, entry, handler;
static unsigned reads, writes, rays, targets;
static bool done;

static void check(bool ok, const char *what) {
    if (!ok) {
        std::fprintf(stderr, "cycle %d: %s (reads %u writes %u rays %u targets %u)\n",
                     cycle, what, reads, writes, rays, targets);
        std::exit(1);
    }
}

extern "C" void bus_read(int addr, int *data) {
    const unsigned a = addr;
    if (a - 0x80000000u < sizeof(ram)) {
        *data = ram[(a - 0x80000000u) / 4];
    } else if (a >= motion && a < motion + 0x70) {
        check(!rays && reads < 2 + 3u * points && a == motion + 4 * reads + (reads >= 2 ? 8 : 0), "motion order");
        *data = reads == 0 ? (points != 0) : reads == 1 ? points : 0;
        ++reads;
    } else {
        check(reads == 2 + 3u * points, "command incomplete");
        check(rays < 64 && a == scan + 4 * rays, "scan order");
        if (!rays) sample = cycle;
        last_sample = cycle;
        *data = 0x3f000000 + rays++;
    }
}

extern "C" void bus_write(int addr, int data, int mask) {
    const unsigned a = addr;
    check(mask == 15, "partial MMIO write");
    if (a == 0x100000) {
        check(output && handler, "missing commit or handler");
        check(data == 1, "unexpected handler count");
        done = true;
    } else if (a >= motion) {
        check(points && writes < 2 && a == motion + 12 - 4 * writes && unsigned(data) == writes + 1, "ack/status");
        ++writes;
    } else if (a == arm + 0x28) {
        check(targets == 8 && data == 1 && !output && writes == (points ? 2u : 0u), "ARM COMMIT");
        output = cycle;
    } else {
        check(rays == 64 && targets < 8 && a == arm + 8 + 4 * targets, "target order");
        check(unsigned(data) == 0x3f000000 + 8 * targets++, "sample to target");
    }
}

extern "C" void irq_lines(int bits) {
    if ((bits & 128) && !entry) irq = cycle;
}
extern "C" void trap_state(int, int cause, int, svBit mret) {
    check(unsigned(cause) == 0x80000007, "unexpected trap");
    if (!mret) entry = cycle;
}
extern "C" void commit_trace(int, svBit, int, int, int rd, int data, svBit mmio) {
    if (entry && rd == 23 && data == 1) handler = cycle;
    if (sample && rd == 10 && data == 0x3f000000) {
        if (mmio && !received) received = cycle;
        if (!mmio && !consume) consume = cycle;
    }
}

int main(int argc, char **argv) {
    check(argc == 2, "expected waypoint count");
    points = std::atoi(argv[1]);
    check(points == 0 || points == 8, "expected 0 or 8 waypoints");
    std::ifstream image("arm_io.bin", std::ios::binary);
    image.read(reinterpret_cast<char *>(ram.data()), sizeof(ram));
    check(image.gcount() > 0 && image.eof(), "bad ELF image");
    VNzeaTile dut;
    for (cycle = 0; !done && cycle < 900000; ++cycle) {
        dut.reset = cycle < 6;
        dut.clock = 0;
        dut.eval();
        if (!start && dut.rootp->NzeaTile__DOT__motion__DOT__fire) start = cycle;
        dut.clock = 1;
        dut.eval();
    }
    dut.final();
    check(done && start && irq > start && entry >= irq && handler > entry && output > last_sample, "missing event");
    check(sample < received && received < last_sample && last_sample < consume && consume < output, "sample use");
    std::printf("ARM PASS points=%d irq_trap=%d irq_handler=%d poll_commit=%d scan_commit=%d last_commit=%d "
                "scan_received=%d scan_use=%d missed=%d\n", points, entry-irq, handler-irq, output-start,
                output-sample, output-last_sample, received-sample, consume-sample, output-start > period);
}
