# Lab 3 — HLS GEMM + DistilBERT

Implementation lives outside this repository in `~/project/capd-lab/acc/`:

- `mmult/mmult_accel.cpp` — 32-lane blocked INT8 GEMM. C simulation passes
  three sizes × three Q/K/V projections, plus a non-multiple-of-32 edge case.
- `cdma/src/Quant_distilBERT.py` — dynamic `qint8` quantization and Q/K/V
  offload. Running it requires the SERVE board.
- `lab_env.yml` is set to `run_bert`; pushing the course repository triggers
  `mmult_bit_gen` (HLS + bitstream) and `acc_deploy` (board run).

`lab3.typ` is the report source. Build from the repository root:

```sh
nix develop --command bash -c 'typst compile --root doc/architecture/exp/reports doc/architecture/exp/reports/lab3/lab3.typ'
```
