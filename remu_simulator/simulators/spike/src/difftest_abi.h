#ifndef REMU_SPIKE_DIFFTEST_ABI_H
#define REMU_SPIKE_DIFFTEST_ABI_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/** XLEN-wide GPR (u64 on the bus; RV32 keeps the low 32 bits, high bits 0). */
typedef struct __attribute__((packed, aligned(8))) {
    uint64_t pc;
    uint64_t gpr[32];
} difftest_regs_t;

/** Memory layout: base + size only; Spike owns the memory */
typedef struct {
    uintptr_t guest_base;
    size_t size;
} difftest_mem_layout_t;

/** Opaque context; owned by spike implementation */
typedef struct spike_difftest_ctx spike_difftest_ctx_t;

/**
 * Initialize spike difftest context.
 * Spike allocates mem_t itself; no external pointers held.
 *
 * @param layout    Memory layout array (guest_base, size)
 * @param n_regions Number of regions
 * @param init_pc   Initial PC (XLEN-wide)
 * @param init_gpr  Initial GPR[32] (XLEN-wide values), may be NULL (then all zeros)
 * @param xlen      32 or 64
 * @param isa       e.g. "rv64im" or "rv32im". VLEN comes from ISA (zvl* in string).
 * @return Context, or NULL on failure
 */
spike_difftest_ctx_t* spike_difftest_init(const difftest_mem_layout_t* layout,
                                          size_t n_regions,
                                          uint64_t init_pc,
                                          const uint64_t* init_gpr,
                                          uint32_t xlen,
                                          const char* isa);

/**
 * Copy initial memory content into Spike-owned memory
 */
void spike_difftest_copy_mem(spike_difftest_ctx_t* ctx,
                             uintptr_t guest_base,
                             const void* data,
                             size_t len);

/**
 * Read memory from Spike (for RefState / diff etc.)
 */
int spike_difftest_read_mem(spike_difftest_ctx_t* ctx,
                            uintptr_t addr,
                            void* buf,
                            size_t len);

/**
 * Write memory to Spike (for state bus write/set)
 */
int spike_difftest_write_mem(spike_difftest_ctx_t* ctx,
                             uintptr_t addr,
                             const void* data,
                             size_t len);

/**
 * Execute one instruction
 * @return 0 success, 1 program exit, -1 error
 */
int spike_difftest_step(spike_difftest_ctx_t* ctx);

/**
 * Get pointer to Spike's internal PC (reg_t). XLEN-wide. Valid until next step/sync.
 */
const uint64_t* spike_difftest_get_pc_ptr(spike_difftest_ctx_t* ctx);

/**
 * Get pointer to Spike's internal GPR[0] (reg_t = uint64_t per register).
 * XLEN-wide; RV32 keeps values in the low 32 bits. Valid until next step/sync.
 */
const uint64_t* spike_difftest_get_gpr_ptr(spike_difftest_ctx_t* ctx);

/**
 * Read one CSR from Spike by address (e.g. 0x300 = mstatus).
 * Returns low 32 bits. For non-existent CSR, returns 0.
 */
uint32_t spike_difftest_get_csr(spike_difftest_ctx_t* ctx, uint16_t csr_addr);

/**
 * Read one FPR from Spike by index (0..31).
 * For RV32F, returns the 32-bit float bits. Only valid when ISA has F extension.
 */
uint32_t spike_difftest_get_fpr(spike_difftest_ctx_t* ctx, size_t index);

/**
 * Sync regs to spike processor (for sync_from)
 */
void spike_difftest_sync_regs_to_spike(spike_difftest_ctx_t* ctx,
                                       const difftest_regs_t* regs);

/**
 * Set the device-driven interrupt lines (MSIP/MTIP/MEIP) in Spike's `mip`.
 *
 * The DUT owns the peripherals, so it decides when a line is asserted; the
 * Spike reference has no devices of its own and must observe the same bitmap.
 * Software-written `mip` bits are not touched: both sides produce those by
 * executing the same CSR instruction.
 */
void spike_difftest_set_mip(spike_difftest_ctx_t* ctx, uint32_t bits);

/**
 * Bytes per vector register (VLEN/8). 0 when no V extension.
 */
size_t spike_difftest_get_vlenb(spike_difftest_ctx_t* ctx);

/**
 * Pointer to Spike's vector register file (32 * vlenb bytes). NULL when no V.
 * Valid until next step/sync.
 */
const uint8_t* spike_difftest_get_vr_ptr(spike_difftest_ctx_t* ctx);

/**
 * Sync DUT vector regs to Spike. data must be 32 * vlenb bytes. No-op when no V.
 */
void spike_difftest_sync_vr_to_spike(spike_difftest_ctx_t* ctx,
                                    const uint8_t* data,
                                    size_t len);

/**
 * Write one vector register in Spike. index in 0..31, data len must be vlenb. No-op when no V.
 */
void spike_difftest_write_vr_reg(spike_difftest_ctx_t* ctx,
                                size_t index,
                                const uint8_t* data,
                                size_t len);

/** Free context */
void spike_difftest_fini(spike_difftest_ctx_t* ctx);

#ifdef __cplusplus
}
#endif

#endif /* REMU_SPIKE_DIFFTEST_ABI_H */
