// FOC current loop, ported from ODrive's Firmware/MotorControl/foc.cpp and
// Firmware/MotorControl/utils.cpp (commit 3a2e4dd1bfbda9e4c534d5c7d8428a99c361e783).
// The port keeps the original Clarke/Park transform, PI gains and saturation,
// inverse Park and SVM; std::optional / InputPort plumbing is folded into a
// plain state struct, and the ARM CMSIS sin/cos table is replaced by the same
// table-plus-interpolation shape.
#include <stdint.h>
#include "sin_table.h"

static const float one_by_sqrt3 = 0.57735026919f;
static const float two_by_sqrt3 = 1.15470053838f;
static const float sqrt3_by_2 = 0.86602540378f;
static const float PI_F = 3.14159265358979323846f;
static const float TIM_1_8_CLOCK_HZ = 168000000.0f;
static const float current_meas_period = 1.0f / 20000.0f;
static const float I_measured_report_filter_k = 1.0f;

static inline float fast_sin(float x) {
    float w = x * (256.0f / (2.0f * PI_F));
    int i = (int)w;
    float f = w - (float)i;
    i &= 255;
    return SIN_TABLE[i] + f * (SIN_TABLE[i + 1] - SIN_TABLE[i]);
}

static inline float fast_cos(float x) { return fast_sin(x + 0.5f * PI_F); }

static inline float fast_sqrt(float x) {
    if (x <= 0.0f) return 0.0f;
    float r = x > 1.0f ? x : 1.0f;
    for (int i = 0; i < 8; ++i) r = 0.5f * (r + x / r);
    return r;
}

static inline bool is_nan(float x) { return x != x; }

struct FocState {
    float integral_d;
    float integral_q;
    float Id_measured;
    float Iq_measured;
};

struct Pwm {
    float a;
    float b;
    float c;
    bool valid;
};

static Pwm svm(float alpha, float beta) {
    float tA, tB, tC;
    int Sextant;

    if (beta >= 0.0f) {
        if (alpha >= 0.0f) {
            if (one_by_sqrt3 * beta > alpha) Sextant = 2;
            else Sextant = 1;
        } else {
            if (-one_by_sqrt3 * beta > alpha) Sextant = 3;
            else Sextant = 2;
        }
    } else {
        if (alpha >= 0.0f) {
            if (-one_by_sqrt3 * beta > alpha) Sextant = 5;
            else Sextant = 6;
        } else {
            if (one_by_sqrt3 * beta > alpha) Sextant = 4;
            else Sextant = 5;
        }
    }

    switch (Sextant) {
        case 1: {
            float t1 = alpha - one_by_sqrt3 * beta;
            float t2 = two_by_sqrt3 * beta;
            tA = (1.0f - t1 - t2) * 0.5f;
            tB = tA + t1;
            tC = tB + t2;
        } break;
        case 2: {
            float t2 = alpha + one_by_sqrt3 * beta;
            float t3 = -alpha + one_by_sqrt3 * beta;
            tB = (1.0f - t2 - t3) * 0.5f;
            tA = tB + t3;
            tC = tA + t2;
        } break;
        case 3: {
            float t3 = two_by_sqrt3 * beta;
            float t4 = -alpha - one_by_sqrt3 * beta;
            tB = (1.0f - t3 - t4) * 0.5f;
            tC = tB + t3;
            tA = tC + t4;
        } break;
        case 4: {
            float t4 = -alpha + one_by_sqrt3 * beta;
            float t5 = -two_by_sqrt3 * beta;
            tC = (1.0f - t4 - t5) * 0.5f;
            tB = tC + t5;
            tA = tB + t4;
        } break;
        case 5: {
            float t5 = -alpha - one_by_sqrt3 * beta;
            float t6 = alpha - one_by_sqrt3 * beta;
            tC = (1.0f - t5 - t6) * 0.5f;
            tA = tC + t5;
            tB = tA + t6;
        } break;
        default: {
            float t6 = -two_by_sqrt3 * beta;
            float t1 = alpha + one_by_sqrt3 * beta;
            tA = (1.0f - t6 - t1) * 0.5f;
            tC = tA + t1;
            tB = tC + t6;
        } break;
    }

    bool valid = tA >= 0.0f && tA <= 1.0f && tB >= 0.0f && tB <= 1.0f && tC >= 0.0f && tC <= 1.0f;
    return {tA, tB, tC, valid};
}

static Pwm foc_step(FocState &s, float vbus, float ia, float ib, float ic,
                    float phase, float phase_vel, float Id_set, float Iq_set,
                    float p_gain, float i_gain) {
    float Ialpha = ia;
    float Ibeta = one_by_sqrt3 * (ib - ic);

    float i_phase = phase;
    float c_I = fast_cos(i_phase);
    float s_I = fast_sin(i_phase);
    float Id = c_I * Ialpha + s_I * Ibeta;
    float Iq = c_I * Ibeta - s_I * Ialpha;
    s.Id_measured += I_measured_report_filter_k * (Id - s.Id_measured);
    s.Iq_measured += I_measured_report_filter_k * (Iq - s.Iq_measured);

    float mod_to_V = (2.0f / 3.0f) * vbus;
    float V_to_mod = 1.0f / mod_to_V;
    float Ierr_d = Id_set - Id;
    float Ierr_q = Iq_set - Iq;
    float mod_d = V_to_mod * (s.integral_d + Ierr_d * p_gain);
    float mod_q = V_to_mod * (s.integral_q + Ierr_q * p_gain);

    float magnitude = fast_sqrt(mod_d * mod_d + mod_q * mod_q);
    float mod_scalefactor = 0.80f * sqrt3_by_2 * 1.0f / magnitude;
    if (mod_scalefactor < 1.0f) {
        mod_d *= mod_scalefactor;
        mod_q *= mod_scalefactor;
        s.integral_d *= 0.99f;
        s.integral_q *= 0.99f;
    } else {
        s.integral_d += Ierr_d * (i_gain * current_meas_period);
        s.integral_q += Ierr_q * (i_gain * current_meas_period);
    }

    float pwm_phase = phase + phase_vel * (80.0f / TIM_1_8_CLOCK_HZ);
    float c_p = fast_cos(pwm_phase);
    float s_p = fast_sin(pwm_phase);
    float mod_alpha = c_p * mod_d - s_p * mod_q;
    float mod_beta = c_p * mod_q + s_p * mod_d;
    return svm(mod_alpha, mod_beta);
}

static inline void uart_putc(char c) { *(volatile uint8_t *)0x10000000 = (uint8_t)c; }
static void uart_puts(const char *s) { while (*s) uart_putc(*s++); }
static void uart_u32(uint32_t v) {
    char buf[12];
    int n = 0;
    if (v == 0) buf[n++] = '0';
    while (v != 0) { buf[n++] = (char)('0' + v % 10); v /= 10; }
    while (n != 0) uart_putc(buf[--n]);
}

extern "C" __attribute__((naked, noreturn, section(".text.start"))) void _start() {
    __asm__ volatile(
        "li sp, 0x87fffff0\n"
        "call foc_main\n"
        "1: j 1b\n"
    );
}

extern "C" __attribute__((noreturn, section(".text.start"))) void foc_main() {
    volatile uint32_t *timer = (volatile uint32_t *)0x00200000;
    volatile uint32_t *finisher = (volatile uint32_t *)0x00100000;

    FocState state = {0.0f, 0.0f, 0.0f, 0.0f};
    const int iterations = 2000;
    float checksum = 0.0f;

    float ia_arr[iterations];
    float ib_arr[iterations];
    for (int i = 0; i < iterations; ++i) {
        float t = (float)i * 0.001f;
        ia_arr[i] = 0.5f * fast_sin(t);
        ib_arr[i] = 0.5f * fast_sin(t - 2.0943951f);
    }

    timer[0] = 1;
    timer[1] = 1;
    timer[0] = 1;
    for (int i = 0; i < iterations; ++i) {
        float t = (float)i * 0.001f;
        float phase = t;
        float ia = ia_arr[i];
        float ib = ib_arr[i];
        float ic = -ia - ib;
        Pwm pwm = foc_step(state, 24.0f, ia, ib, ic, phase, 1000.0f, 0.0f, 1.0f, 0.05f, 100.0f);
        checksum += pwm.a + pwm.b + pwm.c;
    }
    timer[1] = 1;

    uint32_t cycles = timer[3];
    uint32_t steps = timer[2];
    uint32_t cs = (uint32_t)(checksum * 1000.0f);

    uart_puts("foc: iterations=");
    uart_u32((uint32_t)iterations);
    uart_puts(" steps=");
    uart_u32(steps);
    uart_puts(" cycles=");
    uart_u32(cycles);
    uart_puts(" cycles_per_iter=");
    uart_u32(cycles / (uint32_t)iterations);
    uart_puts(" checksum=");
    uart_u32(cs);
    uart_puts("\n");

    *finisher = 0x5555;
    for (;;) {}
}
