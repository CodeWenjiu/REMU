# Cosim RV32 and RV64 DPI interface

The generated design selects XLEN at elaboration. `cosim_wrapper.cpp` is
compiled once per model with `-DCOSIM_XLEN=32` or `-DCOSIM_XLEN=64`.
The host installs its callback table through `cosim_set_dpi_ops` after
loading `libcosim.so`. The model key is checked once in `cosim_create`.

## Signal widths

| Payload | RV32 | RV64 |
| --- | --- | --- |
| Bus address, read data, write data | 32 | 64 |
| Next PC, GPR data, CSR data | 32 | 64 |
| CSR address, GPR index, write strobe | 32 | 32 |
| CSR valid, MMIO flag | 1 | 1 |

The bridge accepts the signed DPI spellings emitted by CIRCT (`int`,
`longint`) and forwards the bit patterns to the matching unsigned Rust
channel. A one-bit `svBit` uses an unsigned byte at the C boundary.
The Rust types are `CosimDpi<W>` and `CommitMsg<W>`, where `W` is the ISA
machine word. The generated `*__Dpi.h` is the source of truth for each
model.

## MMIO and debugging

Strobe bit *i* enables little-endian byte lane *i*. The bus resolves a
device by the first byte of the access. For an XLEN-wide access to a
narrow device, it combines reads and splits masked writes according to
the device access width. An enabled byte outside the device window
raises a bus error. The simulator reports pending bus errors at the next
step boundary.

The debugger stores breakpoint addresses as 32-bit values. RV64 addresses
with the same low word cannot be distinguished by those breakpoints.

## Verification

```nu
just run-app hello_world target=riscv64im backend=cosim difftest=remu sim-opt=watchdog=3x5 --batch
just run-app microbench target=riscv32im backend=cosim difftest=remu app-args=test sim-opt=watchdog=3x5 --batch
```
