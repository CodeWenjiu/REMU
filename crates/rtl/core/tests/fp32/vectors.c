#include <stdint.h>
#include <stdio.h>
#include "softfloat.h"

static uint32_t random_word(void) {
    static uint32_t state = 0x817a23d1;
    state ^= state << 13;
    state ^= state >> 17;
    state ^= state << 5;
    return state;
}

static uint32_t reference(unsigned op, float32_t a, float32_t b, float32_t c) {
    uint_fast8_t rm = softfloat_roundingMode;
    switch (op) {
    case 0: case 1: case 2: case 3:
        if (op & 2) a.v ^= 0x80000000;
        if (op & 1) c.v ^= 0x80000000;
        return f32_mulAdd(a, b, c).v;
    case 4: return f32_add(a, b).v;
    case 5: return f32_sub(a, b).v;
    case 6: return f32_mul(a, b).v;
    case 7: return f32_div(a, b).v;
    case 8: return f32_sqrt(a).v;
    case 9: return f32_eq(a, b);
    case 10: return f32_lt(a, b);
    case 11: return f32_le(a, b);
    case 12: case 13: {
        uint32_t result = op == 12 ? (uint32_t)f32_to_i32(a, rm, true) : (uint32_t)f32_to_ui32(a, rm, true);
        // Unlike ARM's default-NaN specialization, RISC-V converts NaNs to the positive saturation limit.
        if ((a.v & 0x7fffffff) > 0x7f800000) return op == 12 ? 0x7fffffff : 0xffffffff;
        return result;
    }
    case 14: return i32_to_f32((int32_t)a.v).v;
    default: return ui32_to_f32(a.v).v;
    }
}

static void emit(unsigned op, uint32_t a, uint32_t b, uint32_t c) {
    softfloat_exceptionFlags = 0;
    uint32_t result = reference(op, (float32_t){a}, (float32_t){b}, (float32_t){c});
    printf("%x %x %08x %08x %08x %08x %02x\n", op, (unsigned)softfloat_roundingMode,
           a, b, c, result, (unsigned)softfloat_exceptionFlags);
}

int main(void) {
    static const uint32_t edge[] = {
        0, 0x80000000, 1, 0x80000001, 0x007fffff, 0x00800000, 0x80800000,
        0x3f000000, 0x3f800000, 0xbf800000, 0x3f800001, 0x3f7fffff, 0x33800000,
        0x7f7fffff, 0xff7fffff, 0x7f800000, 0xff800000, 0x7fc00001, 0x7f800001,
        0xffc00000, 0x4effffff, 0x4f000000, 0xcf000000, 0x4f800000, 0xffffffff
    };
    const unsigned n = sizeof(edge) / sizeof(*edge);
    softfloat_detectTininess = softfloat_tininess_afterRounding;
    for (unsigned mode = 0; mode < 5; ++mode) {
        softfloat_roundingMode = mode;
        for (unsigned op = 0; op < 16; ++op) {
            if (mode && op >= 9 && op <= 11) continue;
            for (unsigned i = 0; i < n; ++i)
                for (unsigned j = 0; j < (op < 8 || (op >= 9 && op <= 11) ? n : 1); ++j)
                    emit(op, edge[i], edge[j], edge[(i * 7 + j * 13) % n]);
            if (op < 4) emit(op, 0x3f800001, 0x3f7fffff, 0xbf800000);
            for (unsigned i = 0; i < 512; ++i) {
                uint32_t a = random_word(), b = random_word(), c = random_word();
                emit(op, a, b, c);
            }
        }
    }
    return ferror(stdout);
}
