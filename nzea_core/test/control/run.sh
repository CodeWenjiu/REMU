#!/usr/bin/env bash
set -euo pipefail
root=$PWD
rtl=$(realpath "$1")
dir=$root/build/control/$2
mkdir -p "$dir"
cp "build/control/$3/step.hex" "$dir/step.hex"
options=()
if [[ $2 == a0 ]]; then options=(-DBASELINE); fi
cd "$rtl"
timeout 45s verilator --binary -j 4 --timing -Wno-PINMISSING --top-module control \
    --Mdir "$dir/obj" "${options[@]}" -f filelist.f "$root/nzea_core/test/control/control.sv" \
    > "$dir/compile.log" 2>&1 || { tail -24 "$dir/compile.log"; exit 1; }
cd "$dir"
timeout 5s obj/Vcontrol | tee run.log
grep -q '^done ' run.log
diff -u ../expected.txt outputs.txt
