#!/usr/bin/env bash
set -euo pipefail
src=nzea_core/test/control
bash "$src/build.sh"
runs=()
function check_control_core() {
    local name=$1 isa=$2 bpu=$3 rtl=build/control/rtl-$1
    timeout 45s just dump --target core --flow yosys --isa "riscv${isa#rv}" --bpu "$bpu" --outDir "$rtl"
    bash "$src/run.sh" "$rtl" "$name" "$isa"
    runs+=("$name")
}
if [[ -n ${A0_RTL:-} ]]; then
    bash "$src/run.sh" "$A0_RTL" a0 rv32im
    runs+=(a0)
fi
check_control_core im rv32im bimodal:64:4
check_control_core f rv32imf bimodal:64:4
if [[ ${CONTROL_RAS:-0} == 1 ]]; then
    check_control_core btb rv32im bimodal:64:16
    check_control_core ras rv32im bimodal:64:16+ras:8
    check_control_core pht rv32im bimodal:128:16+ras:8
fi
python3 "$src/compare.py" "${runs[@]}"
