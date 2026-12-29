# Keep this source in sync with crates/remu/simulator/simulators/spike/spike.
# Flake source snapshots omit Git submodules.
{ pkgs }:

let
  spikeSrc = builtins.fetchTree {
    type = "github";
    owner = "riscv-software-src";
    repo = "riscv-isa-sim";
    rev = "c09c0cce98696f52abe0fe8c11f93f9ed74dc2bb";
    narHash = "sha256-kJ2hjdsCtSduimnvzBX5cyZK/sowuwkl8U3BdW9ChpI=";
  };
in
pkgs.stdenv.mkDerivation {
  pname = "spike";
  version = "1.1.1-dev";
  src = spikeSrc;
  nativeBuildInputs = [
    pkgs.autoconf
    pkgs.automake
    pkgs.libtool
    pkgs.pkg-config
    pkgs.dtc
  ];
  buildInputs = [ pkgs.zlib ];
  preConfigure = ''
    autoreconf -i
  '';
  configureFlags = [ "--with-boost=no" ];
  meta = {
    description = "RISC-V ISA Simulator (from the remu spike submodule)";
    homepage = "https://github.com/riscv-software-src/riscv-isa-sim";
    license = pkgs.lib.licenses.bsd3;
  };
}
