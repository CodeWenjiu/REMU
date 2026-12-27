---
name: fpga-flow
description: Run the lxb_artix7 FPGA pipeline headlessly — dump the board's RTL, generate its Vivado project (edalize), build the bitstream, program the board over JTAG, and capture an ILA window for pulse. Use when building or programming the board, when Vivado is not found or fails to start, or when an on-board capture is needed; it holds the FHS nix-shell environment and the batch invocation quirks. Board-facing work (build, program, capture) is always a separate task that is asked for first — never run it as a side effect of another request.
---

# fpga-flow

Run the FPGA pipeline for the lxb_artix7 board headlessly: generate RTL → build a bitstream (Vivado synth +
impl) → program the board over JTAG → capture an ILA window for pulse. This skill captures the environment
knowledge (Vivado is not on PATH, runs in an FHS nix shell) and the exact commands.

## Hard rules for on-board work (read before anything else)

1. **On-board verification is its own task, and it is asked for first.** A bitstream build, a `program` and a capture
   are the slow, board-facing steps (build ≈ 30–45 min; program + two captures ≈ 10–15 min). Before starting any of
   them, **stop and ask** — say what will run, what it validates, and what the wall-clock cost is — then wait for a yes.
   Never run them "along the way" inside another request (an edit, a refactor, a question), however related they look:
   the user decides when the board's time is spent, and the machine's. A *simulation* is not board work and needs no
   such ask, but rule 2 applies to it all the same.
2. **No `sleep`-based polling of running jobs — ever, and no background job to "wait for".** A long command belongs in
   the **foreground with a generous `timeout_ms`** (e.g. `just fpga build` with `timeout_ms = 3600000`): the call returns
   exactly when the process ends, and the next command follows immediately. Background execution (`setsid nohup … &`) is
   justified only when there is *real* concurrent work to do; completion is then established by `wait`ing on the job's
   own PID (or by a sentinel file the job writes at its end) — never by sleeping and checking, and never by matching a
   command-line pattern. (Measured: `pgrep -f vivado` also matches the shell running the check, so a build that had
   finished at 12:38 looked "still running" for the next fifty minutes while a `sleep` loop polled it.)

**Current state (2026-12-28)**: the board carries the tile — the generated `Top.sv` (`crates/nzea/fpga/src/pads.rs`) wraps
`BoardLogic` (`crates/nzea/fpga/src/board.rs`) and owns every pin: the oscillator's global buffer, the clocking wizard
(`Clocks` in `crates/nzea/fpga/src/clocks.rs` and `ClockingWizard` in `crates/nzea/fpga/src/ip/clocking_wizard.rs`),
the reset network (`BoardLogic`'s `ResetSync` instances in `board.rs`: named reasons, one synchronizer per domain), the serial
boot loader (`crates/nzea/fpga/src/boot.rs`, `BootDdr`: the host frames `magic (0xB007B007) + addr + size + words` at
115200, the core is held until the frame's last word has landed), the memory the loader writes and the core fetches through
(`crates/nzea/fpga/src/memory.rs` and `memory/adapter.rs`, `DdrPath`: the board's DDR3, one domain crossing and the
whole-burst adaptation), the tile itself (`crates/nzea/tile/src/lib.rs`: the riscv32i core at the configured board clock,
no caches, finisher/CLINT, and the 16550 the loaded program prints through — its `txd` leaves this level on the `UART_TX`
pin), the LED panel (`Blinkers` in `crates/nzea/fpga/src/boot.rs`), and an ILA debug core the netlist flow creates —
so the pipeline below ends at "the LEDs say the design is alive, `just probe load` loads a program, and its printing
arrives on `just probe monitor`". A scenario reaches into the design as `dut.<instance>` (`dut` is the top itself; there
is no wrapper above it; the board logic is under `dut.boardLogic.*`). The DDR3 device controller
(`crates/nzea/fpga/src/ddr3.rs` and `ddr3/controller.rs`) is instantiated inside `BoardLogic`; its pad wrappers live
in `crates/nzea/fpga/src/pads/ddr3.rs`.

## The pipeline (one command per stage)

```sh
# 1. Dump the board's RTL — the main dump, `--target fpga` (board and isa default to lxb_artix7 / riscv32i).
#    `--probes <glob>[,<glob>]` keeps those probes and makes the build a debug one; without it the dump carries
#    no probe logic and the implementation inserts no ILA core.
just dump --target fpga
just dump --target fpga --probes 'ddrLat*,finished'   # a debug build of the same design

# 2. Build the bitstream (synth + impl) — headless, ~20-45 min on this machine (the implementation runs with
#    `Performance_ExplorePostRoutePhysOpt` plus `AggressiveExplore` on the route and post-route phys-opt steps: the
#    command side's 4.375 ns cross-grid path and the DDR3 controller's congested pocket both need it).
just fpga build

# 3. Program the FPGA over JTAG — board must be connected via the Digilent JTAG cable.
just fpga program

# 4. Capture an ILA window (board programmed with an ila build) and analyze it.
just fpga capture                                 # trigger immediately (default)
just fpga capture lxb_artix7 riscv32i 'finished=1' # or arm on one probe's compare value
pulse --wave build/fpga/lxb_artix7/riscv32i/vivado/capture.named.vcd info

# No board needed: a scenario under xsim, against the IP's official models.
just fpga sim
```

`just fpga build` regenerates the Vivado project from the dumped RTL first — the project's file list follows the
dump — so the only RTL step to remember is `just dump --target fpga`. To regenerate the project alone, the
underlying `crates/nzea/fpga/scripts/vivado-project.nu` can still be run directly.

Success signals: `just fpga build` ends with `Bitstream generation completed` and writes
`build/fpga/lxb_artix7/<isa>/vivado/nzea_fpga.bit`; `just fpga program` prints
`INFO: FPGA xc7a200tfbg484-2 programmed.`; on the board, LED1 blinks (50 MHz domain, ~0.7 Hz) and LED2 blinks at
~3 Hz (the wizard's 100 MHz domain) until a loaded program writes the finisher, after which LED2 goes steady — **if only
LED1 blinks, the wizard's IP or its clock path is at fault**, which is why there are two. A capture tells the same story
without eyes: no reason holds (`buttonPin` 1, `pllLocked` 1, `bootHoldN` 1), the reset domains are out of reset (0), and
`finished` 1 once the loaded program has run.

## Environment knowledge (critical, non-obvious)

Vivado 2023.2 is **not on PATH** and will not run from a plain shell:

- Install root: `/mnt/data/tools/Xilinx/Vivado/2023.2`
- It is a Linux binary with a `/bin/bash` shebang, but NixOS has no `/bin/bash`, so it must run inside an FHS
  environment: `nix-shell crates/nzea/fpga/scripts/vivado-batch.nix`
- `vivado-batch.nix` is a copy of the Xilinx `shell.nix` (full library set) with the **blocking GUI launch
  stripped** from the profile. The original `shell.nix` ends with a bare `vivado` that starts the GUI and blocks
  forever — never use it for batch work.

### How to drive Vivado headlessly

`nix-shell --run` / `--command` are **unreliable** under this FHS env (the `runScript` is an interactive bash).
The working pattern is to **pipe commands via stdin**, which is what `vivado-flow.nu` / `ila-capture.nu` do:

```bash
nix-shell crates/nzea/fpga/scripts/vivado-batch.nix <<NIXEOF
cd "$VIVADO_DIR"
vivado -mode batch -source build_all.tcl -nolog -nojournal
NIXEOF
```

Always use `-mode batch -nolog -nojournal`; batch exits after the script runs.

## Generated artifacts

A board's build tree follows the one layout rule every level's dump uses — `build/<target>/<platform>/<isa>` — with the
board as the platform: `build/fpga/lxb_artix7/<isa>/`. Under it:

| Path | Written by | Purpose |
|------|-----------|---------|
| `*.sv`, `filelist.f` | `just dump --target fpga` (`nzea_cli` + `firtool`) | the design's RTL and its file list |
| `Top.sv`, `Bufg.sv`, `TopResetSync.sv`, `Ddr3IdelayCtrl.sv`, `Ddr3DqPads.sv`, `Ddr3DqsPads.sv`, `Ddr3CkPads.sv`, `Ddr3SdrPads15.sv`, `Ddr3SdrPads3.sv`, `Ddr3SdrPads1.sv`, `Ddr3DmPads.sv`, `Ddr3LevelPads.sv` | `just dump --target fpga` (`fpga::pads::emit` and `pads/bufg.rs` / `pads/ddr3.rs`) | the board top and hand-written primitive bodies, listed in `filelist.f` |
| `ila_debug.tcl`, `ila_capture.tcl`, `ila_probes.map` | same (`ProbeTable::emit` in `fpga/ila.rs`) | the debug script (what the impl run sources), the capture script and the VCD rename map; written only when probes are kept |
| `ip_*.tcl`, `ipfiles.f` | same (`ClockingWizard::emit` in `fpga/ip/clocking_wizard.rs`) | one snippet per instantiated vendor IP, listed in `ipfiles.f` |
| `board.xdc`, `uart.xdc`, `ddr3.xdc`, `busCdc.xdc`, `xcdfiles.f` | same (`XdcRegistry` in `fpga/xdc.rs`, registered by `boards/lxb_artix7.rs` `BoardXdc`, `pads/xdc.rs`, `memory/xdc.rs`) | the constraints, one file per part of the design that declares pins or timing exceptions — the level's own pins, the serial line, the DDR3 bus, the bus CDC — listed in `xcdfiles.f`; edit the Rust, not the tree |
| `simfiles.f` | same (`ClockingWizard::emit`) | the IP's simulation sources, paths under the generated-IP root (see the xsim section) |
| `resolved-config.json` | same (`nzea_cli`) | the explicit generator/config record; the xsim flow requires `"generator": "nzea-rust"` |
| `vivado/build_all.tcl` | `just fpga build` (its first step, edalize) | one-shot: project → synthesis → impl → bitstream |
| `vivado/program.tcl` | same | JTAG programming, attaching the impl's `.ltx` probes file |
| `vivado/nzea_fpga.bit` | `build_all.tcl` | the bitstream |
| `vivado/nzea_fpga.runs/impl_1/*.ltx` | impl | ILA probes file (without it the hw manager cannot see the ILA core) |
| `vivado/capture.vcd`, `capture.named.vcd` | `just fpga capture` | the raw and probe-renamed capture |
| `xsim/ipgen/` | `just fpga sim` (when needed) | the flow's own copy of the IP project, keyed by the snippets — simulating never touches the board's tree |
| `xsim/<name>/` | `just fpga sim` | a scenario's work dir: `files.prj`, `xsim.log`, `<name>.vcd` |

Both `build_all.tcl` and `program.tcl` `cd` to the work root first (edalize's scripts assume cwd = work root,
e.g. run.tcl copies the bitstream to `[pwd]/nzea_fpga.bit`), so they work wherever Vivado is launched.

**Pitfall: `just fpga build` does NOT regenerate RTL.** It regenerates the Vivado project and synthesizes the
`.sv` files already under `build/fpga/.../`. After any RTL change under `crates/nzea/` you must re-run
`just dump --target fpga` first, or you build a bitstream from stale RTL.

## IP: how it is created, and where the facts live

The project is generated by `crates/nzea/fpga/tools/vivado/vivado-project.py` (**edalize**, run through `uv`), which:

- reads the RTL through the dump's `filelist.f` (not a directory glob — a glob would pick up modules a previous
  dump left behind);
- `source`s the vendor-IP snippets the dump listed in `ipfiles.f`;
- writes `build_all.tcl` and `program.tcl`.

The IPs themselves are generated by the Rust modules that instantiate them
(`crates/nzea/fpga/src/ip/clocking_wizard.rs`, driven by `Clocks` in `crates/nzea/fpga/src/clocks.rs`):
`ClockingWizard::emit` writes `ip_<name>.tcl` at dump time and adds it to `ipfiles.f`, so the IP's ports and its
configuration cannot disagree with the RTL. `ClockPlan` (`inMHz:outMHz[@deg,…]`) is the clocking fact, and the
**primitive is derived from it**, never stated: the PLL when a PLL configuration expresses the plan exactly (a small
integer search against the PLL's own ranges), the MMCM — the superset — otherwise. The plan itself is not stated by
anyone: `Clocks` collects each requested grid (key = frequency+phase, so `200@0` and `200@45` are two grids), and
`fpga::pads::emit` materializes the wizard once from those asks (splitting a non-exact core clock onto its own
`clk_wiz_core` PLL/MMCM when needed, see `Clocks::core_pll_if_needed`). The module is named after the IP
(`clk_wiz_0`, and `clk_wiz_core` for a split core clock), so the generated snippet and the wrapper match by
construction.

**The clock path is the design's, and it matters** (`crates/nzea/fpga/src/pads.rs`): the oscillator feeds the
main wizard's input *as it is* (`clk_in1` on raw `CLK_50M`) — a clock generator's input wants the IO buffer's own path,
which is what its compensation is about — and the design's own logic (both blinkers, the reset synchronizers, the
ILA's clock) runs off a **global buffer** of it (`Bufg` in `crates/nzea/fpga/src/pads/bufg.rs`; `Top.sv`
instantiates `Bufg clk50Buffer`). Letting the tool insert that buffer instead puts it on the generator's input too,
and a **PLL then fails the IO-clock DRC** (`REQP-1712: ... with COMPENSATION mode ZHOLD must be driven by a clock
capable IO`) — the pin itself is fine (J19 is an MRCC); the buffer on the input path is not. The MMCM's rule
tolerates it, which is how the design got away with it until the plan derived a PLL.

The ILA is **not** an IP here: it is a debug core the implementation run creates on the synthesized netlist — and
only when the dump kept a probe (see below), so nothing about it goes through the IP machinery.

## ILA: probes, capture, and pulse

- **The ILA is a debug core the netlist flow creates, not RTL — and only for a debug build.** The RTL only states
  what *could* be watched: a signal is marked where it lives — `nzea_fpga::ila::mark("<name>", value)`
  (`crates/nzea/fpga/src/ila.rs`, one line in the owning module) — and the sampled domain's net is kept with
  `ila::clock(value)`. `mark` creates a wire named `probe_<name>` carrying `(* mark_debug = "true" *)` (what Vivado
  preserves a net by) and takes the value's **own width**; `clock` keeps the wire `ila_clock`.
  **What is kept is the dump's selection**: `--probes` matches the declared names (comma/whitespace separated globs,
  `*` any run), and a declaration outside it creates neither the wire nor a table entry. The CLI wraps elaboration in
  `ila::with_probes(args.probes, || …)`; with no `--probes` the dump has no `probe_` wires, no `ila_clock`, no
  `ila_*.tcl`/`ila_probes.map`, and the implementation inserts no ILA core — the production bitstream carries neither
  the area nor the timing cost. A kept declaration holds a wire named `probe_<name>` carrying
  `(* mark_debug = "true" *)` and takes the value's own width.
  **Current probes**: with `--probes '*'`, the board's marked signals include the reset/status group from
  `BoardLogic` in `board.rs` (`buttonPin`, `pllLocked`, `ddr3TapsReady`, `ddr3Ready`, `ddr3Reset`, `bootHoldN`,
  `bootReset`, `coreReset`, `timeReset`, `board50Reset`, `board100Reset`, `finished`), the loader's seven in
  `boot.rs` (`bootState`, `bootMagic`, `bootAddr`, `bootWords`, `bootWritten`, `rx_data`, `rx_valid`), the memory
  path's four in `memory.rs` (`ddrLatLast`, `ddrLatMax`, `ddrGapLast`, `ddrGapMax`), and the DDR3 controller's
  probes in `ddr3/controller.rs` (state, calibration, alignment and bus forensics, including `calibrated`, `state`,
  `tap`, `captured00`…`captured12`, `failTaps`, `accesses`, …). Depth is 1024, sampled on the design's buffered
  50 MHz clock (kept as the wire `ila_clock`). The table's order is the order the statements were made, so a probe's
  index moves if that order does; the rename map keeps the queries by name. A declared name must also not *contain*
  another (the leaf search is a substring match, so both searches would find both nets): the elaboration refuses it
  rather than a build failing on the count twenty minutes later.
- **Declarations are gated by the dump's selection; the consumer is `ProbeTable::emit`.** The session is collected
  by `ila::with_probes` in `crates/nzea/fpga/src/ila.rs` and cleared per dump; the CLI calls
  `probes.emit(dir)` after `pads::emit`. `ProbeTable::emit` writes the three artifacts (`ila_debug.tcl`,
  `ila_capture.tcl`, `ila_probes.map`) and, with an empty table, *removes* an earlier dump's artifacts, because the
  project generator hooks the implementation run on the debug script's presence. `emit` also rejects a kept table
  whose clock was never kept (`ila::clock` missing). The Rust tests in `crates/nzea/fpga/tests/ila.rs` pin selection,
  `mark_debug` lowering, widths, the clock requirement and the artifact lifecycle.
- **Do not use SystemVerilog `bind` for board probes.** Vivado synthesis silently drops `bind` — the bound module
  never reaches the netlist (verified with a minimal `dont_touch`-marked tap that came out of `synth_design` as nothing,
  and by a board build whose only clue was `CRITICAL WARNING: Could not find module 'u_ila_0'`). The board path keeps
  marked nets as plain wires and connects them in the netlist debug script instead.
- **The debug script is the dump's `ila_debug.tcl`, and `build_all.tcl` attaches it to the implementation run** as
  `STEPS.OPT_DESIGN.TCL.PRE` on `impl_1` (presence-driven: no file, no hook). The implementation run sources it with
  the *synthesized* netlist open, where `create_debug_core` exists; the core is implemented by the run itself
  (opt_design implements debug cores automatically — do **not** call `implement_debug_core` there, it demands a saved
  design).
- **The script finds every net by name.** `ila_leaf` searches marked nets by leaf (`get_nets` first, then
  `get_nets -hier`; the shallower matches win when synthesis copied a net deeper), excluding the debug core's own nets
  (`NAME !~ u_ila_0*`: connecting a probe makes the tool insert `<core>_<net>`, and a declared name can be a prefix of
  a longer one such as `probe_locked` / `probe_lockedPlane`, whose search would otherwise find the core's net too).
  `ila_path` searches a bound instance's own level by path. A declared bus survives synthesis bit by bit
  (`probe_count[0]` … `[25]`) and `ila_bits` connects its bits in index order; a search that does not come back with
  the number of nets the width declares fails the build loudly (`ILA: '…' matched N nets`), never silently. The clock
  is kept as its own wire (`ila_clock`, the sampled domain's net) and resolved like a mark.
- `just fpga capture` (e.g. `... 'finished=1'`, or `'bootState=6'` for "a load just ended") drives the dump-generated
  `ila_capture.tcl` in the same batch FHS env: it finds the part, attaches the impl `.ltx` (required — without it
  `get_hw_ilas` is empty), sets `TRIGGER_POSITION` to `depth/4`, and triggers — immediately by default (empty or
  `snapshot`), or armed on one probe's compare value (`just fpga capture lxb_artix7 riscv32i '<probe>[=<value>]'`;
  the probe is the semantic name, resolved through `ila_probes.map` to the manager's net name, the value decimal or
  `0x…`, default 1, and must fit the probe width) — uploads the window and writes `capture.vcd`. Then the capture
  script runs `probe vcd-rename` (`cargo run --release --quiet -p probe_cli -- vcd-rename`) applying
  `ila_probes.map` → `capture.named.vcd`.
- **The rename map keys on the declared nets, not on `probeN`.** Vivado's export names the probes after the *nets*
  the core samples (`probe_<name>`, or an instance path for a bound place), so the map's net keys do the renaming;
  the bare `probeN` keys beside them catch an export that names the signal after the core's port. Every key is
  generated from the declarations, so a rename cannot make the map and the RTL drift apart.
- **pulse semantics for this export**: the VCD's timescale is `1 ps` and timestamps are per-sample (10 ns step
  at 50 MHz); there is no clock signal in the dump, so analyze with `value`/`property` at sample indices rather
  than the default posedge-clock `--on`. `_TRIGGER`/`_WINDOW`/`_GAP` marker signals are included.
- **A build that lost its ILA** now fails loudly in the impl run (the script's name search errors on 0 matches); if
  the capture says `no ILA core in the programmed device`, check the impl run's log for the `ILA:` lines and the
  `.ltx` (`nzea_fpga.runs/impl_1/*.ltx`) before blaming the capture script.
- **`REQP-1712` (IO clock DRC) points at the clock path, not at the pin.** A PLL whose `CLKIN` ends up behind *any*
  buffer fails it; the design must feed the generator's input from the IO buffer's own net (see the clock path note
  above) and buffer the fabric itself.
- Vivado 2023.2 trigger quirks (verified on-board): per-probe compare values live on the `hw_probe` object
  (`TRIGGER_COMPARE_VALUE`, e.g. `eq1'b1`); `CONTROL.TRIGGER_CONDITION` only accepts AND/OR, and edge values
  like `eq1'bF` are accepted but never fire.
- A timed-out capture can leave orphan `cs_server`/`hw_server` processes spinning at 100% CPU — kill them with
  `pkill -9 -f cs_server; pkill -9 -f hw_server` before the next build.

## xsim scenarios (IP simulation)

Board-only debug of anything touching a vendor IP is the slowest loop there is; a scenario simulates the dumped RTL
against the IP's official models under xsim. It works from the dump alone — no bitstream, no board:

```sh
just fpga sim                                    # run the default scenario (TopSmoke) from build/fpga/<board>/<isa>
just fpga sim TopSmoke lxb_artix7 riscv32i 1     # ...and let it dump a waveform
just fpga sim-rust BootLoad riscv32i 900         # ...or from the isolated build/rust/<isa>/fpga tree, 900 s timeout
nu crates/nzea/fpga/scripts/xsim.nu --list              # enumerate the scenarios
```

**The scenario's own wall-clock budget is a flag, and the recipe's default is short.** `xsim.nu --timeout <seconds>`
kills a run that takes longer (a hung scenario must fail, not hang the recipe); its default is 300 s, and `just fpga sim`
does not pass one — `just fpga sim-rust` defaults to 900 s. Anything but the smoke scenarios should go through the script
directly and can raise the budget, for example:

```sh
nu crates/nzea/fpga/scripts/xsim.nu --rust --name BootLoad --isa riscv32i --timeout 5400
```

`just fpga sim` and `just fpga sim-rust` run against the dump tree named by `resolved-config.json`; the flow requires
a Rust-native dump (`"generator": "nzea-rust"`), not just a matching directory name. `Ddr3Bringup` is excluded from
the scenario list: it reaches into the design as `u_top.soak.*`, and the old soak master is absent from the boot top,
so the run would fail to elaborate. `BootLoad` is the scenario that covers the boot path today.

A killed run exits 124 and its log simply stops (a 300 s kill looks like a hang until you read the exit code). Run it in
the foreground per the hard rules above: it is long, not unattended.

What a scenario is (`crates/nzea/fpga/sim/<name>.sv`, module name = file stem):

- **self-checking**: `$fatal` on failure, and print `<name>: PASS` on success — the flow fails a run whose log lacks
  that line, and the recipe fails with the flow;
- a **watchdog** (`#<n>; $fatal`) so a stuck design fails instead of hanging the recipe;
- `$test$plusargs("dump")` gating `$dumpfile("<name>.vcd")` — the waveform is opt-in (`--vcd`);
- it never hand-writes an IP model: the simulation must run the vendor's own files (that is xsim's whole point). A
  vendor TB that ships with an IP is reused verbatim, with only the name of the instantiated module changed.

Scenario-specific sources live in `<name>.f` beside it: one `<path> [xvlog flags]` entry per line, relative to the
repo root, `#` starting a comment; vendor models live there rather than in the IP emitter.

The flow compiles these lists in `build/fpga/<board>/<isa>/xsim/<name>/` (or under `build/rust/<isa>/fpga[-fast-boot]/`
for `sim-rust`):

- the design: the dump's `filelist.f` (the same list the board build compiles);
- the IP's simulation sources: the dump's `simfiles.f` — one path per line, under the generated-IP root — elaborated
  with `-L unisims_ver -L secureip`. The flow generates its own copy of the IP project under `xsim/ipgen/`, keyed by
  the snippets' content (a changed snippet regenerates; nothing else does), running `generate_target all` and
  `synth_ip` to produce the simulation netlists;
- the scenario itself, its `<name>.f` sources, and `glbl.v`.

Reading the waveform: the VCD carries the real timescale and, unlike an ILA export, every module's `clock` port —
so pulse's default clock (`posedge clock`) may pick the wrong one. Give it the scenario's own when querying:
`pulse value --wave <name>.vcd --on 'posedge CLK_50M' ...`. (An ILA export has no clock signal at all; there pulse
falls back to one cycle per sample.)

## Serial / UART (the loader's line, and the program's print)

The board's UART is a CH340 (`1a86:xxxx`, driver `ch341`); prefer the stable `/dev/serial/by-id/` alias over
`/dev/ttyUSB*`, whose number changes between sessions:

```sh
ls -l /dev/serial/by-id/
# → usb-1a86_USB_Serial-if00-port0 -> ../../ttyUSB1
```

The `probe` crate (`crates/probe/cli`, binary `target/release/probe` in the repo's Cargo workspace, reached as
`just probe <cmd>`) is the host tool for the whole loop, and the board now carries both its ends — the loader (RX)
and the tile's 16550 (TX), one line, both told 115200:

```sh
just asm2hex --test print_only /tmp/hello.hex            # assemble a test program (`--list` shows the tests)
just probe load /tmp/hello.hex --addr 0x80000000         # magic-frame the hex into RAM; the loader holds the core
just probe load app.elf                                  # ...or hand it an ELF32: its segments carry the addresses
just probe monitor                                       # stream RX with timestamps, Ctrl-C to stop → "HELLO"
just probe reset                                         # reset-only frame: restart from the reset vector, RAM kept
```

`load` takes either form, told apart by the file's own bytes. An ELF is what remu builds (`--platform remu`'s
`remu_app_*`): its `PT_LOAD` segments' **file bytes** are sent as one contiguous run (gaps zero-filled, refused past
256 KiB of padding), so the core is held for the whole load and starts once, on a complete image; `--addr` does not
apply to it. A segment's `memsz` tail (`.bss`, heap, stack — 128 MiB of it in remu's apps) is *not* written: an ELF's
own startup is what clears what it needs, exactly as under remu's loader.

What the program may assume (the contract is the tool's, not documented anywhere else): a store of one byte to the
16550's THR at `0x1000_0000` prints it — no polling, no divisor programming (the divisor is hardware's, fixed at
`clockHz/115200`); the finisher window is at `0x0010_0000` (writing it steadies LED2); programs are linked at
`0x8000_0000` (`asm2hex`'s default). The tile's 16550 (`crates/nzea/device/src/uart.rs`) is a single-byte
transmitter with no FIFO, and the board's default core clock is 100 MHz (`just dump --target fpga`), so a program
that issues back-to-back `putc` stores can outrun the line; poll LSR.THRE (or rely on the bus wait) when that matters.

Note: `probe` and `pulse` are members of one repo-level Cargo workspace (`Cargo.toml` at the repo root, members
under `crates/probe/` and `crates/pulse/`); `linkedProjects` in `.zed/settings.json` lists that single manifest, and
it disables rust-analyzer auto-discovery — a *new, separate* Rust workspace would have to be added there or
rust-analyzer will silently not load it.

## Troubleshooting

- **A timing exception that matches nothing is silent.** Vivado logs `[Vivado 12-508] No pins matched '<pattern>'` in
  the synth log, drops the command and carries on; the paths are then analyzed at their un-relaxed requirement.
  Measured on this board: the DDR3 level pins ran 1.5 ns of data against a 1.875 ns requirement, and the build failed
  timing by up to 0.76 ns; with a matching pattern the same paths read 4.375 ns and pass. For a *hierarchical* search
  the pattern is matched against the full path, so a leading `*/` names nothing at all — `*levelDrive/D1` is the form
  that matches. After a build, `grep 'No pins matched' <run>/synth_1/runme.log` (and the same for impl) must print
  nothing; `Top_timing_summary_postroute_physopted.rpt` must say `All user specified timing constraints are met`.
- **`vivado` not found / bad interpreter** — you're outside the FHS env. Run through `vivado-flow.nu` /
  `ila-capture.nu`, which pipe into `nix-shell vivado-batch.nix`.
- **nix-shell hangs** — you're using the original `/mnt/data/tools/Xilinx/shell.nix` (GUI profile blocks). Use
  `vivado-batch.nix`.
- **`create_project -force` wipes runs** — expected; each build is a full rebuild.
- **Program finds no target** — board not connected / JTAG cable unplugged / hw_server not running. Check with
  `lsusb` (the Digilent cable shows as `0403:…`, the CH340 as `1a86:…`).
- **A constraint on a missing port** — an XDC line for a port the top does not declare is an error in Vivado. The
  constraints are now generated with the dump, one file per part of the design that declares pins (`board.xdc` for the
  level's own pins, `uart.xdc` for the serial line, `ddr3.xdc` for the DDR3 bus, `busCdc.xdc` for the bus CDC; all
  listed in `xcdfiles.f`), so they follow the top by construction: add the lines in the Rust beside the pads —
  `crates/nzea/fpga/src/boards/lxb_artix7.rs` (`BoardXdc`), `crates/nzea/fpga/src/pads/xdc.rs` (UART/DDR3
  pins), `crates/nzea/fpga/src/memory/xdc.rs` (bus CDC) — and re-dump. The board's full pin map (UART, HDMI, …)
  stays the vendor's `A7_lite.xdc` beside them, kept as reference.
- **Vivado residue files** (`vivado.jou`, `vivado_pid*.str`, `*.backup.log`) are gitignored; delete freely.
