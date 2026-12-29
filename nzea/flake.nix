{
  description = "Flake configuration for nzea";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    utils.url = "github:numtide/flake-utils";
    rust-overlay.url = "github:oxalica/rust-overlay";
    rust-overlay.inputs.nixpkgs.follows = "nixpkgs";

    # nixGL wraps a store-built GUI program so it finds the host's GPU drivers on a
    # non-NixOS machine. The input is pinned here and the dev shell carries the wrapper,
    # so `just wave` reads flake.lock instead of re-resolving the upstream branch.
    nixGL.url = "github:nix-community/nixGL";
    nixGL.inputs.nixpkgs.follows = "nixpkgs";
    nixGL.inputs.flake-utils.follows = "utils";

    circt-nix.url = "github:xinpian-tech/circt-nix/xinpian-main";
  };

  outputs =
    {
      nixpkgs,
      utils,
      rust-overlay,
      circt-nix,
      nixGL,
      ...
    }:
    utils.lib.eachDefaultSystem (
      system:
      let
        pkgs = import nixpkgs {
          inherit system;
          overlays = [ (import rust-overlay) ];
        };

        # The Rust FFI needs matching shared C APIs from the same LLVM/CIRCT build.
        native = circt-nix.packages.${system};
        libllvm = native.libllvm.override { buildSharedLibs = true; };
        mlir = native.mlir.override { buildSharedLibs = true; };
        circt = native.circt.override {
          inherit libllvm mlir;
          buildSharedLibs = true;
        };
        circtInstall = pkgs.symlinkJoin {
          name = "circt-install";
          paths = [ circt circt.lib circt.dev ];
        };
        mlirInstall = pkgs.symlinkJoin {
          name = "mlir-install";
          paths = [ libllvm mlir mlir.dev ];
        };

        # The course's LaTeX report template: medium TeX Live plus the packages
        # main.tex pulls in beyond the medium scheme.
        texlive = pkgs.texliveMedium.withPackages (ps: with ps; [
          ctex
          zhnumber
          circuitikz
          mdframed
          cleveref
          fontsize
          subfigure
          multirow
          fandol
          zref
          needspace
          wrapfig
        ]);

        # icsprout55 PDK (ysyx branch for yosys-sta compatibility)
        icsprout55 = pkgs.fetchFromGitHub {
          owner = "openecos-projects";
          repo = "icsprout55-pdk";
          rev = "ysyx";
          sha256 = "sha256-G7rYBZQ9l6kFy+u3Q1lvPbps/VJ6Oogv2+gJjRW+KYI=";
        };

        # icsprout55 SRAM macro: a single-port 1RW 8192x32 (32 KiB) instance from the
        # ECOS Factory compiler, shipped as a release asset of the PDK's sibling repo.
        # Unpacked so the synthesis flow reads its Verilog (behavioural model and
        # stub) and Liberty directly.
        ics55Sram = pkgs.runCommand "ics55_ecos_sram_8192x32_m16" { } ''
          mkdir -p $out
          tar xzf ${
            pkgs.fetchurl {
              url = "https://github.com/openecos-projects/ics55_ecos_sram/releases/download/sram-v1-c7d505223a5a2d71fd3a6dc86704bb8fff55e82bfb8fa63abcaa3d2d48b14830/ics55_ecos_sram_8192x32_m16.tar.gz";
              hash = "sha256-pDdox8pDR3s07WZXHq6/VwxDbdOKEzciE7AvVoryf1k=";
            }
          } -C $out --strip-components=1
        '';

      in
      {
        devShells.default = pkgs.mkShell {
          packages = [
            pkgs.just
            pkgs.nushell
            pkgs.clang.cc
            circtInstall
            mlirInstall

            # === RTL simulation / analysis ===
            pkgs.iverilog # 4-state simulation
            pkgs.verilator
            pkgs.veridian
            pkgs.surfer
            nixGL.packages.${system}.nixGLIntel # surfer's GL wrapper on a non-NixOS host

            # === Synthesis / STA ===
            pkgs.yosys
            pkgs.ieda

            (pkgs.rust-bin.nightly.latest.default.override {
              targets = [ "riscv32im-unknown-none-elf" ];
              extensions = [
                "rust-src"
                "clippy"
                "rust-analyzer"
                "llvm-tools-preview"
              ];
            })
            pkgs.sccache

            # === FPGA toolchain ===
            pkgs.nextpnr # P&R (nextpnr-himbaechel with Gowin uarch)
            pkgs.nextpnr-xilinx # P&R (nextpnr-xilinx, retained for future use)
            pkgs.python3Packages.apycula # gowin_pack, gowin_bba
            pkgs.uv # python package manager
            pkgs.openfpgaloader # Bitstream flashing via USB-C

            # === Reports ===
            pkgs.typst # weekly reports, slides and lab reports
            pkgs.tinymist # Typst language server for the editor
            pkgs.pdfpc # the presenter `just report` opens
            pkgs.noto-fonts-cjk-sans # CJK glyphs typst cannot ship itself
            pkgs.noto-fonts-cjk-serif
            texlive # xelatex/latexmk for the course LaTeX template
            pkgs.unzip # extract the template on first use
          ];

          env = {
            PDK_PATH = icsprout55;
            SRAM_PATH = ics55Sram;

            CIRCT_INSTALL_PATH = circtInstall;
            MLIR_INSTALL_PATH = mlirInstall;
            TYPST_FONT_PATHS = "${pkgs.noto-fonts-cjk-sans}/share/fonts:${pkgs.noto-fonts-cjk-serif}/share/fonts";
          };
        };
      }
    );
}
