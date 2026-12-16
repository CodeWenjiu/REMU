from hashlib import sha256
from pathlib import Path
from subprocess import run
from tempfile import TemporaryDirectory
from urllib.request import urlopen
from zipfile import ZipFile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
OUT = ROOT / "build/fp32"
ARCHIVES = {
    "HardFloat-1": "6b3757c9fbfa2230c6a2b84605e39372cb589dd7500e979c4f0b8ecc8a03b14b",
    "SoftFloat-3e": "21130ce885d35c1fe73fc1e1bf2244178167e05c6747cad5f450cc991714c746",
}


def unpack(work, names):
    for name in names:
        digest = ARCHIVES[name]
        archive = OUT / f"{name}.zip"
        if not archive.exists():
            with urlopen(f"https://www.jhauser.us/arithmetic/{archive.name}", timeout=30) as response:
                data = response.read()
            if sha256(data).hexdigest() != digest:
                raise ValueError(f"unexpected download: {archive.name}")
            archive.write_bytes(data)
        if sha256(archive.read_bytes()).hexdigest() != digest:
            raise ValueError(f"checksum mismatch: {archive}")
        with ZipFile(archive) as package:
            package.extractall(work)


def prepare(work):
    src = work / "HardFloat-1/source"
    modules = ["HardFloat_primitives", "HardFloat_rawFN", "RISCV/HardFloat_specialize", "isSigNaNRecFN",
               "fNToRecFN", "recFNToFN", "mulAddRecFN", "divSqrtRecFN_small", "compareRecFN", "recFNToIN", "iNToRecFN"]
    # Release 1 redeclares this ANSI output as a wire, which Icarus 13 rejects.
    div = src / "divSqrtRecFN_small.v"
    text = div.read_text()
    if text.count("    wire sqrtOpOut;") != 1:
        raise ValueError("unexpected divider source")
    div.write_text(text.replace("    wire sqrtOpOut;", ""))
    rtl = work / "Fp32Probe.sv"
    run(["iverilog", "-E", "-g2012", "-I", src / "RISCV", "-I", src, "-o", rtl,
         *(src / f"{name}.v" for name in modules)], check=True)
    vendor = rtl.read_text()
    rtl.write_text("/* verilator lint_off WIDTH */\n" + vendor + "\n/* verilator lint_on WIDTH */\n"
                   + (HERE / "Fp32Probe.sv").read_text())
    return rtl


if __name__ == "__main__":
    import sys
    OUT.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(prefix="nzea-hardfloat-", dir="/tmp") as directory:
        work = Path(directory)
        unpack(work, ["HardFloat-1"])
        Path(sys.argv[1]).write_text(prepare(work).read_text() + (HERE / "FpIssue.sv").read_text())
