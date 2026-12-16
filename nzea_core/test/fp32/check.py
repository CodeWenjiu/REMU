from pathlib import Path
from subprocess import run
from tempfile import TemporaryDirectory
import os
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / "nzea_core/src/back/fp"))
from hardfloat import ARCHIVES, OUT, prepare, unpack


def reference(work):
    soft = work / "SoftFloat-3e"
    lib = soft / "build/Linux-x86_64-GCC"
    run(["make", "-s", "-j4", "SPECIALIZE_TYPE=ARM-VFPv2-defaultNaN"], cwd=lib, check=True)
    run(["gcc", "-O2", "-Wall", "-Wextra", "-I", soft / "source/include", HERE / "vectors.c",
         lib / "softfloat.a", "-o", work / "vectors"], check=True)
    with (work / "vectors.txt").open("w") as vectors:
        run([work / "vectors"], stdout=vectors, check=True)


def check(work):
    unpack(work, ARCHIVES)
    reference(work)
    rtl = prepare(work)
    run(["iverilog", "-g2012", "-gstrict-expr-width", "-s", "probe_tb", "-o", work / "probe.vvp",
         rtl, HERE / "probe_tb.sv"], check=True)
    run(["vvp", "probe.vvp"], cwd=work, check=True, timeout=180)
    synth = OUT / "synth"
    synth.mkdir(exist_ok=True)
    env = dict(os.environ, HDL_DIR=str(work), SYNTH_DIR=str(synth), DESIGN="Fp32Probe")
    run(["yosys", "-q", "-g", "-l", synth / "yosys.log", "-c", "synth/yosys/yosys.tcl"],
        cwd=ROOT, env=env, check=True)
    run(["nu", "synth/flow/sta.nu", synth, "Fp32Probe"], cwd=ROOT, check=True)


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(prefix="nzea-fp32-", dir="/tmp") as directory:
        check(Path(directory))
