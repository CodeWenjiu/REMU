# pulse — Roadmap

pulse is a waveform event engine and query tool for RTL debugging.
It replaces wavepeek with a simpler, layered design: signal queries at the bottom,
named-event composition in the middle, and a minimal query CLI at the top.

Start with a module-local definition and a small counterexample. Generalize
repeated patterns in `std.pulse`. Extend the evaluator only when a query needs
new state or value semantics. The CLI owns inputs, execution and output.

## Architecture

```
┌─────────────────────────────────────────┐
│  Query layer   (pulse_cli)              │
│  $ pulse property --scope '*icache'    │
│      --eval 'blocked(valid, ready)'    │
│      --cycles 0-3000 --count --json    │
└──────────────────┬──────────────────────┘
                   │ parses/normalizes, binds scopes
┌──────────────────▼──────────────────────┐
│  Expression layer (pulse_wave)          │
│  ast / parser (winnow) / walk / eval    │
│  intervals / rows / reductions          │
│  stdlib = std.pulse functions           │
│  .pulse files per RTL module            │
└──────────────────┬──────────────────────┘
                   │ reads signal values via wellen
┌──────────────────▼──────────────────────┐
│  Engine layer   (wellen)                │
│  Opens FST/VCD, per-signal value access │
└─────────────────────────────────────────┘
```

### Optional design semantics

`pulse_wave` opens raw waveforms without looking for other files. A project adapter implements `pulse_wave::Resolver` and supplies `Symbols` for each selected scope. A resolver can map logical names to physical signals with checked widths, define groups of constants and expand names into standard-library calls. The evaluator and query cache operate on the resulting bindings.

`pulse_nzea` maps `nzea_trace` metadata into those symbols. `pulse_cli` selects the adapter per command with `--trace` or per comparison input with `--trace-a` and `--trace-b`. Rust callers import `pulse_nzea::PulseExt` for `.with_trace()` and `.with_trace_file()`. `nzea_test::simulate_with_trace` attaches the elaborated design directly. See the [query examples](wave/docs/skills/pulse.md#nzea-waveform-metadata).

## Phases

### Phase 1 — Core commands (pulse_wave)

- [x] Open FST/VCD waveforms (wellen backend)
- [x] `info`: time scale, bounds, top-level scopes
- [x] `scope`: tree / flat listing, substring filter, `*` glob unique-match
- [x] `signal`: signal names within a scope
- [x] `value`: point/range sampling (`--at 100,200-400,-100,100-`)
- [x] JSON output contract (`--json` on every command)

### Phase 2 — Property engine

- [x] `.pulse` event-definition files (`name = expr` per line, `--` comments)
- [x] Scope applied at query time (`--scope` / `--event SCOPE`), not in the file
- [x] Boolean event composition (`&&`, `||`, `!`)
- [x] Value comparison (`==`, `!=`, `<`, `<=`, `>`, `>=`; dec/`0x` literals)
- [x] Cross-module event reference via namespace prefix (`Cache.miss`)
- [x] Fail-fast on undefined signals/namespaces (no silent empty results)
- [x] Repeatable `--eval`: shared evaluation, multi-column union table
- [x] `--count` (match counts), `--max` (post-eval truncation), `--cycles`
  (window constraint — the primary speed lever)

### Phase 3 — Temporal operators

- [x] `A -> B` : first B after A (FIFO pairing)
- [x] `A ->N B` : B exactly N cycles after A
- [x] `A --N B` / `A N-- B` / `A N--M B` : B within [N before, M after] A
  (single origin semantics; degenerate forms are shorthand)
- [x] `A ~> B` : every B after A (overlapping)
- [x] `A ~~ B` : interval from A to B
- [x] `A |-> B` : A implies B same cycle
- [x] `A >>N B` : pipeline sequence
- [x] `sig[N]` : true for N consecutive cycles
- [x] Operators are composable with `&&`/`||`/`!` and each other
- [x] Standard library functions for `rise`, `fall`, `stable`, `fire`, `blocked`,
  `unpaired_starts` and `unpaired_ends`. `change` and `is_x` expose value history
  and unknown states.
- [x] `pair` keeps pending starts per key, accepts a global clear signal and
  emits intervals in completion order. `filter` keeps interval endpoints intact.
  `starts` and `ends` select endpoint events.
- [x] `sample`, `at_end` and `duration` project events and intervals into rows.
  `group_by` partitions the inputs of `count`, `sum`, `min`, `max`, `mean`,
  `percentile` and `histogram`.

### Phase 4 — Query CLI (pulse_cli)

- [x] `pulse info` / `scope` / `signal` / `value` / `property` / `skill`
- [x] `value --changes`: one row per tick where any requested signal value
  differs from the previous tick (full-trace scan; aligned multi-signal rows
  for change-set diffing; 2026-09-14)
- [x] `plot`: render a waveform window as hand-generated SVG (zero deps) —
  step polylines, X/Z bands, hex labels on vector changes, `--mark` event
  lines/bands, cycle+tick axis (2026-09-14)
- [x] `plot --at FROM-TO`: tick-domain window (raw ticks, tick-only axis),
  `--px-per-sample` spacing, and vector labels only on runs wide enough to
  hold the text (2026-12-13)
- [x] Typst plugin (`crates/pulse/plugin`): exports the `plot --at` renderer to
  Typst's wasm sandbox for the lab reports — the host passes VCD/FST bytes and
  a JSON spec, the plugin returns SVG, so the report build runs no external
  tool (2026-12-13)
- [x] `diff`: compare two waveforms aligned by cycle index — signal-level
  (`--signals`: first cycle with a value difference + diverged list) and
  event-level (`--eval`: first cycle where an expression disagrees); bypasses
  the single-`--wave` path via `--wave-a`/`--wave-b` (2026-09-14)
- [x] `property` and `diff` share `--event SOURCE SCOPE NAME` bindings. `diff`
  compares `sample` and `duration` rows by occurrence and reports the first
  mismatched or missing row with the original timestamps from each waveform.
- [x] `batch -` runs commands as input arrives and reuses the waveform.
- [x] `--max` (post-eval truncation), `--count` (match counts)
- [x] `--cycles` window guidance documented in the pulse skill
- [x] Flat-export names: an ILA VCD's variables carry their path (`ddr3/state`),
  and expressions accept the slash, so `property` / `plot --mark` / `diff --eval`
  reach on-board captures (2026-10-17; the fixture in
  `cmd/property/core.rs`'s tests pins the reads against hostile ids — `#0`,
  `$0`, `A/` vs `a/`, `;/`)
- [ ] ~~`query` / `timeline`~~ — rejected: primitives + pipe composition
  (timeline = property's `{from,to}` list; kept out to keep the CLI surface
  minimal)

### Phase 5 — nzea integration

- [x] event files, added on demand (用到再说 principle): `crates/rtl/cache/src/cache.pulse`
  and the core's per module under `crates/rtl/core/src/`
- [ ] Module-level event files under `events/` subdirectories (not needed so
  far; per-module `*.pulse` files at module root serve the same purpose)
- [x] `pulse skill` command packages the agent skill in the binary
- [x] `pulse` skill installed at `.agents/skills/pulse/`
- [x] `nzea-debug-loop` skill updated to use pulse
- [x] `wavepeek` skill retired; wavepeek submodule removed

### Phase 6 — Composable programs

- [x] `eval [SCRIPT.pulse]` and `diff [SCRIPT.pulse]` read definitions, `fn` functions and ordered `emit` statements. `property` remains an alias. The same compiled signal expressions drive `plot --mark` and `value --at match(...)`.
- [x] Separate per-cycle signals, timestamped streams and terminal summaries. Reject malformed projections, nested summaries and out-of-scope state references before signal loading.
- [x] `map`, `filter` and `scan` compose on single-field streams, retaining both endpoints. A clocked `scan` advances every cycle. A stream `scan` advances on each surviving row. Each state holds one nullable u64 and resets at the window boundary.
- [x] Define `prev`, `when`, `running_count`, `running_sum`, `hold` and `streak` in the standard library. Arithmetic uses unsigned wrapping operations. Division by zero yields unknown.
- [x] Iterate rows directly for comparison and aggregation. Exact percentiles retain the values. Histograms retain bins. Other summaries keep constant state per group. Clocked scans and sliding sums still scale with the window length.

The executable examples in `cli/tests/queries.rs` cover reversed replies, state reset, lexical scope, unknown data, comparison, and the effect of ordering filter and scan. The [Pulse guide](wave/docs/skills/pulse.md) documents the language and command syntax.

### Phase 7 — Shared execution plans

- [x] Lower ordered `eval` outputs into typed projections, row operations and reductions. Group structurally equal source/projection pairs, then intern row operations by parent, operation, seed and expanded expression. Bind fresh state for each execution. Keep output order and duplicate outputs.
- [x] Execute each group in one pass with one nullable value per active stage. A filtered row skips descendants. An unknown value remains a row. `diff` uses the same bound operators with independent iterators for the two traces.
- [x] Read arithmetic and delayed fields on demand. Follow nearby signal changes with a cursor and seek for sparse or reversed reads. Eliminate work after the last filter in `count` while checking every referenced name.
- [x] Keep one compiled program and one window per open waveform. Re-read definitions on each request. Reuse masks and intervals only with the same clock table, bounds and resolved signals. Retain at most 256 entries and 16 MiB of vector payload between requests. This budget excludes loaded waveform data, expression keys and working memory during a query.

Run `cargo build --locked --profile pulse-release -p pulse_cli` and `nu --no-config-file crates/pulse/cli/tests/bench.nu` in the development shell. Pass `--binary PATH` to measure another build with profiling support. The Nushell fixture generates 16,384 cycles and checks every response. The following release measurements are local medians in microseconds for execution alone. Each fresh sample follows a different one-cycle query to evict the plan and window while keeping the waveform open. Each warm sample repeats the same request. Both use 11 observations.

| Query | Previous fresh | Shared fresh | Previous warm | Shared warm |
|---|---:|---:|---:|---:|
| Count requests | 363.96 | 107.77 | 367.89 | 2.14 |
| Mean keyed latency | 1516.34 | 422.92 | 1481.36 | 19.22 |
| Mean, max and histogram | 1607.66 | 464.61 | 1601.70 | 59.64 |
| Three branches over a shared scan | 1684.56 | 355.41 | 1671.88 | 249.42 |
| 1024-cycle lookahead | 32.88 | 28.35 | 32.46 | 2.24 |

`PULSE_PROFILE=1` writes nanoseconds to stderr. `source` includes reading definitions, `compile` includes output parsing and expansion, `bind` resolves signals and the clock, `execute` includes result construction, and `output` includes formatting and printing. `parse` and `expand` are subtotals of `compile` on a plan miss. For the shared scan the fresh compile median was 20.65 µs, including 9.07 µs parsing and 4.74 µs expanding. The separate end-to-end table includes CLI parsing, pipes and Nushell job messaging. Its first request may reuse work from a previous query. The hot column uses seven repeats.

Temporal masks, paired intervals, clocked scans and sliding sums still materialize per window. Exact percentiles retain the input values. Distinct projections may traverse the same cached events separately.

## Design decisions captured

| Decision | Rationale |
|----------|-----------|
| No scope in `.pulse` file | Same events file reusable across tile/core/fpga hierarchies; scope bound via `--event SOURCE SCOPE NAME` (supports `*` unique-match) |
| Temporal operators are composable | They reduce to per-cycle booleans; `(a -> b) && c` is valid — supersedes the early "terminal" design |
| Full expression engine | Parser (winnow) + AST + generic walkers (`walk::transform`/`visit`); all passes are node-level callbacks |
| Alignment in the expression | Plain events compare cycles. Sampled rows compare occurrences, allowing extra stalls. |
| Project adapters | `pulse_wave` owns general waveform queries. `pulse_nzea` depends on it and `nzea_trace`. The CLI and simulation tests opt in at their entry points. |
| JSON output on demand | `--json` flag on every command; text output stays the default for humans |
| Full-value history | Use `delay(x, n)` or `prev(x)` for values and `x ->1 1` for a predicate. Missing history yields an unknown value or a false temporal match. |
| Standard library | `std.pulse` and user functions share lexical AST substitution. Parameters preserve the caller's signal scope. |
| Window queries | `A n--m B` uses a forward cursor. `window_sum(x, n, m)` uses a sliding sum and tracks unknowns. Both include the origin and clip at the selected boundaries. |
| Shared work | Cache computed columns, masks and intervals per window. Limit displayed rows before serialization. Keep a single clock table for repeated batch queries. |
