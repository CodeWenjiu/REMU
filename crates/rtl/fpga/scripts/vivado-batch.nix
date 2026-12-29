{
  pkgs ? import <nixpkgs> { },
}:

pkgs.buildFHSEnv {
  name = "vivado-fhs-env";

  targetPkgs =
    pkgs: with pkgs; [
      libxcrypt-legacy
      stdenv.cc.cc
      stdenv.cc.cc.lib
      glibc
      zlib
      libuuid

      # Use ncurses5 to avoid the tic.pc issue
      ncurses5

      libx11
      libxext
      libxrender
      libxtst
      libxi
      libxft
      libxcb
      libxrandr
      libxinerama
      libxcursor
      libxmu
      libxpm
      libxaw
      libxt
      libsm
      libice
      libxcomposite
      libxdamage
      libxfixes
      libxv
      libxvmc

      libGL
      libGLU
      mesa

      freetype
      fontconfig
      cairo
      pango
      harfbuzz
      gdk-pixbuf
      atk
      pixman

      glib
      gtk3
      qt5.qtbase
      qt5.qtx11extras

      gcc
      binutils

      bash
      coreutils
      findutils
      gnugrep
      gnused
      gawk
      which
      file
      unzip
      nettools
      procps

      libpng
      libjpeg
      libtiff
      expat
      dbus
      systemd

      xhost
      xauth
      xset
      xdpyinfo
    ];

  multiPkgs =
    pkgs: [
    ];

  runScript = "${pkgs.coreutils}/bin/env";

  profile = ''
    export VIVADO_ROOT="/mnt/data/tools/Xilinx/Vivado/2023.2"
    export PATH="$VIVADO_ROOT/bin:$PATH"
    export XILINX_VIVADO="$VIVADO_ROOT"
    export LD_LIBRARY_PATH="/usr/lib:/usr/lib64:/lib:/lib64:$LD_LIBRARY_PATH"
    export LIBRARY_PATH="/usr/lib:/usr/lib64:/lib:/lib64:$LIBRARY_PATH"
    unset WAYLAND_DISPLAY
    export XILINX_LOCAL_USER_DATA="no"
  '';
}
