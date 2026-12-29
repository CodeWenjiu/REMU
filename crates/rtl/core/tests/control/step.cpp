#include "foc_kernel.h"
#ifndef __riscv
#include <stdio.h>
#endif

static volatile float inputs[][3] = {
    {0.59064f, 0.07772f, 0.115f},
    {0.59064f, 0.07772f, 0.103f},
    {0.59034f, 0.07791f, 0.098f},
    {0.59071f, 0.07743f, 0.093f},
};

static void timer(int offset) {
#ifdef __riscv
    ((volatile uint32_t *)0x00200000)[offset] = 1;
#else
    (void)offset;
#endif
}

static void report(float value) {
    uint32_t bits;
    __builtin_memcpy(&bits, &value, sizeof(bits));
#ifdef __riscv
    *(volatile uint32_t *)0x8000c000 = bits;
#else
    printf("%08x\n", bits);
#endif
}

static __attribute__((noinline)) void foc(FocState &state, float t, float ia, float ib) {
    timer(0);
    auto pwm = foc_step(state, 24.0f, ia, ib, -ia - ib, t, 1000.0f, 0.0f, 1.0f, 0.05f, 100.0f);
    timer(1);
    report(pwm.a);
    report(pwm.b);
    report(pwm.c);
    report(pwm.valid ? 1.0f : 0.0f);
    report(state.integral_d);
    report(state.integral_q);
    report(state.Id_measured);
    report(state.Iq_measured);
}

static __attribute__((noinline)) void contact(float *sensor, float x, float y, float z) {
    timer(0);
    float depth = (0.0937835826958042f + 0.01f) - z;
    float raw[3] = {};
    if (depth > 0.0f) {
        float dx = x - (0.5906439143742067f + 0.003f);
        float dy = y - 0.07771711953459341f;
        float square = dx * dx + dy * dy;
        float radius = 1.0f;
        for (int i = 0; i < 14; ++i) radius = 0.5f * (radius + square / radius);
        float allowed = (0.0105f - 0.010f) + (depth < 0.002f ? depth : 0.002f);
        float penetration = radius - allowed;
        if (penetration > 0.0f && radius > 1.0e-6f) {
            float magnitude = 5000.0f * penetration;
            raw[0] = -magnitude * dx / radius;
            raw[1] = -magnitude * dy / radius;
            raw[2] = 0.2f * magnitude;
        }
        if (depth > 0.01f) raw[2] += 20000.0f * (depth - 0.01f);
    }
    float shift[3];
    for (int i = 0; i < 3; ++i) {
        sensor[i] += 0.2f * (raw[i] - sensor[i]);
        shift[i] = sensor[i] / 3000.0f;
    }
    timer(1);
    for (int i = 0; i < 3; ++i) {
        report(sensor[i]);
        report(shift[i]);
    }
}

#ifdef __riscv
extern "C" __attribute__((naked, section(".text.start"))) void _start() {
    asm volatile("li sp, 0x80010000\n"
#ifdef __riscv_flen
                 "li t0, 0x2000\ncsrs mstatus, t0\n"
#endif
                 "call run_control\n1: j 1b");
}
extern "C" void run_control() {
#else
int main() {
#endif
    FocState state = {};
    float sensor[3] = {};
    for (int i = 0; i < 4; ++i) {
        float t = (float)i * 0.001f;
        foc(state, t, 0.5f * fast_sin(t), 0.5f * fast_sin(t - 2.0943951f));
    }
    for (auto &tip : inputs) contact(sensor, tip[0], tip[1], tip[2]);
#ifdef __riscv
    *(volatile uint32_t *)0x00100000 = 1;
#endif
}
