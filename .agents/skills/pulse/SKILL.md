---
name: pulse
description: Use Pulse to analyze VCD, FST or GHW waveforms, compose .pulse scripts, compare traces, diagnose latency or stalls, and assess or extend the expression language, standard library or CLI. Start by testing a minimal expression on a small trace.
---

Use `pulse` for waveform questions. Treat waveform files as CLI inputs, not as text files to inspect directly.
The CLI is `target/release/pulse_cli`, repo-root relative (not on `PATH`) — the last bullet of this document has
the build-and-run one-liner; use it, so a stale binary cannot answer wrongly.

## Compose before extending

1. Define the observable. Decide what counts as an event, which clock and window apply, what identifies a transaction, and whether timing differences matter.
2. Find existing module-local `.pulse` definitions. Try the smallest `--eval` on a short trace and check a counterexample. A missing command alone says nothing about expressibility.
3. Keep RTL policy in named definitions beside the relevant module once a real query needs them. Use `--event` namespaces to combine modules. Keep one-off presentation or external joins in a consumer of `--json`.
4. Put reusable compositions in `property/expr/std.pulse`. Before proposing a primitive, show the attempted expression, the expected rows, and the concrete information it loses. For example, `req_tag == rsp_tag` compares one cycle. Requests 3, 4 followed by replies 4, 3 require remembering outstanding keys across cycles.
5. Extend the shared evaluator for missing semantics and test reuse from another query. Reserve CLI changes for input sources, execution and output. Keep this skill and `crates/pulse/wave/docs/skills/pulse.md` in sync.

## Safety and operating posture

- Do not read `.fst` or `.ghw` files with generic text/binary tools. Avoid raw `.vcd` reads too; large dumps will waste context and can hide timing semantics.
- Confirm or infer these before expensive queries: waveform path, user goal, relevant scope/signals if known, clock if relevant, and target cycle window if any.
- Keep output bounded by default: use `--cycles` to narrow the window and `--max` to cap match count. Use unbounded output only when the expected result size is small or the user explicitly asks for it.
- Prefer `--json` for scripts, aggregation, and agent-side post-processing. Parse the envelope and check for error fields before trusting counts.
- The waveform path comes from `--wave <FILE>` or the `NZEA_TRACE_FST` environment variable. All commands share these global options: `--wave` and `--json`.

## Progressive disclosure

Use the installed binary as the source of truth for exact syntax, defaults, and build-specific features:

    pulse --help
    pulse help <command>
    pulse skill        # print this skill document (self-bootstrapping)

Before using any command in a nontrivial way, read `pulse help <command>`. Do this instead of trying to guess spellings.

## Mental model (read this first)

Pulse scripts compose events, intervals, sampled rows and summaries. The CLI supplies waveforms and runs the script.

| Verb | Command | Answers |
|---|---|---|
| Discover | `info` / `scope` / `signal` | What is in this dump? |
| Query | `eval` (alias `property`) | When did X happen, what did it carry, and how often? |
| Read value | `value` | What value did X have then? |
| Show | `plot` / `diff` | Draw it / compare two runs |

Two time domains, one shared TimeBase (the posedge table):

- **tick** = raw waveform timestamp (`--at` bare numbers, `value` samples)
- **cycle** = Nth posedge of `clock` (`--cycles`, `--at Nc`, `property` matches)

Cross-cutting composition (no new verbs):

- `property --sample EXPR` — read values while finding events (commit-log style).
- `value --at 'match(EXPR)'` — use the event language as a time-point source.
- `--json` everywhere; `property` matches carry `{cycle, tick}` pairs so no
  manual conversion is ever needed.

The canonical workflow: `info` → `scope` → pick signals → `property` to find
interesting cycles → `--sample` (or `value --at match()`) to read the scene.

## Command routing by task

- Dump bounds, time unit, top-level scopes: `info`.
- Hierarchy discovery: `scope`.
- Signal discovery inside a known scope: `signal` (JSON carries each
  signal's bit `width` and `vector` flag, so rename-map keys and
  constant-folding checks can be derived from metadata alone).
- State at explicit timestamp(s) or ranges: `value`.
- Timestamps/ranges where a boolean or temporal event expression is true: `property`.
- **Event + value in one pass**: `property --sample EXPR` attaches a value
  column to every match (commit log in one command).
- **Events as time points**: `value --at 'match(EXPR)'` samples signals at
  every tick where the event expression fires — same evaluator as `--eval`.
- Render a waveform window as SVG (for humans/docs): `plot`.
- Compare two waveforms (pass/fail, before/after a fix): `diff`.
- Event files and cross-module composition: `property --event` + `--eval` (see below).
- Counting event occurrences (match counts, no range lists): `property --count`.
- Many queries in one process (one waveform load, shared signal cache):
  `batch` (see below).
- Machine parsing or aggregation: `--json` on every command.

Start most investigations with:

    pulse info --json

When names are unknown, use built-in discovery before shell filtering large outputs:

    pulse scope  --filter '<substring>' --flat --json
    pulse signal --scope <SCOPE> --json

`scope --filter` is a plain substring match, not a regex. `--flat` prints full
`TOP.a.b` paths (suitable for piping); without it, output is a tree with `+`
markers for unexpanded children. Use `--root <PATH>` to start from a specific
scope and `--depth <N>` to limit expansion.

## Naming discipline

Choose one naming mode per command:

- With `--scope <SCOPE>`, use signal names relative to that scope in `--signals`, `--eval`, `--on`, and `--event` files.
- Do not mix `--scope TOP.NzeaTile.icache` with references like `TOP.NzeaTile.icache.clock` in the same query.
- A **flat export** (an ILA VCD) has one scope and no sub-hierarchy: its variables *are* named by their
  path — `ddr3/state`, `soak/errors`. Reference those names verbatim in `--signals`, `--eval`,
  `--sample` and `match(...)`; a leaf alone (`state`) does not exist.
- If name lookup fails, run `scope`, then `signal --scope <SCOPE>`, then rewrite the query in one naming mode.

SCOPE accepts a `*` glob pattern that must match **exactly one** scope in the
whole hierarchy — hierarchy-agnostic, so the same query works for tile-level
and core-level dumps:

    pulse signal --scope '*icache'          # TOP.NzeaTile.icache or TOP.icache
    pulse value  --scope '*.core.ifu.ras'   # unique match required

Zero matches and multiple matches are both errors (multiple lists the
candidates). Prefer `*` patterns over hardcoding `TOP.NzeaTile...` paths.

## Running a Pulse program

Use `eval` for waveform analysis. The existing `property` spelling accepts the same arguments. Start with `pulse --wave crates/pulse/cli/tests/reversed.vcd eval --eval 'count(req)'`. The answer is 2.

A program has one statement per line. Define a name with `name = expression`, define a pure function with `fn name(parameters) = expression` and request output with `emit expression`. Lines beginning with `--` are comments. For example, save the following as `latency.pulse`.

    fn slow(xs, limit) = filter(xs, item() > limit)
    tx = pair(req, rsp, req_tag, rsp_tag)
    latency = duration(tx)
    emit latency
    emit running_sum(latency)
    emit slow(latency, 2)

Run `pulse --json --wave crates/pulse/cli/tests/reversed.vcd eval latency.pulse --eval 'mean(latency)'`. The four outputs are [2, 4], [2, 6], [4] and 3. Script outputs precede extra `--eval` expressions. Use `pulse diff latency.pulse --wave-a A --wave-b B` to compare the same streams by occurrence. Reductions belong in `eval`. Use `batch` to run multiple CLI commands against one open trace.

Functions in an `--event` module can be called as `Bus.slow(...)`. Free signal names in a function use its defining scope. Arguments keep the caller's scope. Functions may call other functions. Recursion is rejected. Keep modules free of `emit` so their users can choose outputs.

### Choosing a time domain and result shape

| Shape | Composition | Meaning |
|---|---|---|
| Signal | `prev(data)`, `streak(busy)` | One value at each selected clock edge |
| Stream | `sample(req, tag)`, `duration(tx)` | Ordered records with start and end timestamps |
| Summary | `mean(latency)`, `count(group_by(tx, at_end(tag)))` | A terminal result, optionally partitioned by key |

A bare signal used as a predicate tests its most significant bit. Use `data != 0` for a nonzero vector test. A plain event expression emits matching cycles. To inspect a numeric signal at every cycle, write `sample(1, expression)`. `when(x)` converts a predicate to 0 or 1.

- `delay(x, n)` reads a full value n cycles back. `prev(x)` is a one-cycle delay. Missing history is unknown. `window_sum(x, before, after)` includes both bounds and clips at the query edges. Unknown inputs make the sum unknown until they leave the window. Bounds are unsigned literals or parameters bound to literals.
- Arithmetic uses unsigned 64-bit values. `+`, `-` and `*` wrap on overflow. `div(a,b)` and `a % b` return unknown for zero divisors. A slash remains part of a signal path. Arithmetic propagates unknowns. `select(test, yes, no)` uses the chosen branch. An unknown test selects the false branch.
- `map(rows, expression)` and `filter(rows, predicate)` operate on one-field samples or durations. `item()` reads the current value, and free signals use the row start. Both operations preserve the original endpoints. `filter(tx, predicate)` before projection tests the start of each interval. Use `at_end(x)` as a sample field or grouping key to read its end.
- `scan(input, initial, update)` starts with an unsigned literal and emits the updated state after each input. `state()` reads the previous state and `item()` the current input. A signal advances once per cycle. A duration or single-field sample advances once per surviving row, in stream order. Each scan owns one nullable unsigned 64-bit state. The state resets at the left edge of `--cycles`. The update may use arithmetic, comparisons, boolean operators, `is_x`, `select` and external signals. Apply temporal operators to external signals before using them in the update. A future reference to the state itself is invalid.
- `running_sum(x)` works in either domain. `running_count(req)`, `streak(stall)` and `hold(req, data, 0)` are clocked functions from `std.pulse`. To reset on a signal, use `scan(req, 0, select(reset, 0, state() + item()))`. To count transactions above a threshold, use `count(filter(latency, item() > 2))`.

## nzea waveform metadata

Pulse uses only the waveform unless you explicitly supply metadata. A `trace.json` next to the waveform has no effect. The first command below works on any dump with those signals. The second uses the `trace.json` from the matching nzea RTL build to resolve Bundle fields, channel operations and enum constants.

    pulse --wave run.fst eval --eval 'valid && ready'

    pulse --wave run.fst eval --trace rtl/trace.json --scope '*dcache' \
        --eval 'sample(top.req.fire, top.req.bits.addr)' \
        --eval 'count(refillState == RefillState.Run)' --json

- Pass `--trace FILE` to `eval` (alias `property`), `value` or `plot` on each command that needs nzea semantics, including individual lines in a batch. A missing or malformed file is an error. If a testbench renames an instance and the waveform lacks its module type, add `--scope tb.dut --module DCache` alongside `--trace FILE`.
- Logical paths use the RTL field spellings from the declaration. Vector ports use numeric segments such as `ins.0.req.valid`. A Decoupled channel provides `.fire` and `.blocked` using the standard library. These predicates use the same samples as explicit valid/ready expressions. When the simulator updates signals on the selected edge, a testbench sampling clock just before that edge can capture the handshake inputs.
- Named events use the metadata of their own scope. Explicit event namespaces take precedence over a same-named field. For example, `Cache.top.req.bits.addr` reads the request address in the scope bound to `Cache`.
- Use leaf paths in `--signals`, and expressions in `--eval`, `--sample`, `value --at 'match(...)'` and `plot --mark`. The `signal` command lists the physical names that actually survived lowering and simulation. Missing signals and width mismatches are errors. Check the build and scope before interpreting an absent signal.
- `diff` takes `--trace-a A/trace.json` and `--trace-b B/trace.json` independently. Each side without a file uses physical signals. Use both options to compare enum encodings across builds or to bind `--module NAME` on both sides.
- Raw signals and ordinary event scripts also work without nzea metadata. The cache and Rust issue event files need matching trace metadata.

### Native Rust queries

Use `pulse_wave::Pulse` for ordinary waveforms. Open a waveform once and reuse the scope across assertions.

    let mut wave = pulse_wave::Pulse::open("run.vcd")?;
    let mut bus = wave.scope("tb.bus")?;
    assert_eq!(bus.count("valid && ready")?, 2);

For nzea semantics, import `pulse_nzea::PulseExt` and call `.with_trace(design.trace())` or `.with_trace_file(path)?`. The `nzea_test` crate re-exports both `Pulse` and `PulseExt`. Its `simulate_with_trace` helper attaches the elaborated design automatically and `dut(path)` binds the module to a testbench instance.

    use pulse_nzea::{Pulse, PulseExt};

    let mut wave = Pulse::open("issue.vcd")?.with_trace_file("rtl/trace.json")?;
    let mut issue = wave.scope_as("tb.dut", "Middle")?
        .events(include_str!("../../src/middle/issue.pulse"))?;
    assert_eq!(issue.cycles("operand_wait")?, [13, 14]);
    assert_eq!(issue.count("uop_move")?, 1);

- `scope(path)` selects one scope. After attaching metadata, use `scope_as(path, module)` for a renamed instance. `events(text)` accepts local definitions and functions. Query each expression directly in Rust instead of using `emit`.
- The default time base is the local `clock` rising edge or every timestamp if the signal is absent. `clocked_by(scope, signal)` requires that clock. `window(start..end)` selects a nonempty, in-bounds half-open range and keeps absolute cycle numbers.
- `count(event)` counts point events or intervals. `cycles(event)` returns point-event cycles. `rows(expr)` returns event, interval or sample rows with `from` and `to` endpoints (cycle and tick) and `Vec<Option<u64>>` values. Missing values remain `None`. Use CLI `eval` for aggregate expressions such as histograms.

## Event definitions and cross-module composition

Named events make queries reusable and let one `--eval` span multiple scopes.

An event set binds a source to a scope and gives it a namespace name:

    pulse property --trace rtl/trace.json \
        --event crates/rtl/cache/src/cache.pulse            TOP.NzeaTile.icache          Cache \
        --event crates/rtl/core/src/middle/retire.pulse TOP.NzeaTile.core.middle.wbu Wbu \
        --eval "Wbu.commit_fire && Cache.blocked" \
        --cycles 0-3000 --max 10 --json

- `--event SOURCE SCOPE NAME` consumes **three separate arguments** (repeatable).
  SOURCE is either a `.pulse` file or an inline `name = expr` string; quote the
  inline source when it contains spaces: `--event "bus_transfer = req_valid && req_ready -> resp_valid" TOP.NzeaTile.icache Icache`.
  SCOPE accepts the same `*` unique-match glob as `--scope`.
- Inside the eval expression, `Namespace.name` references a defined event;
  bare names resolve to the `--scope` (default: top-level module).
- Undefined signals are an error, never a silent empty result. Undefined event
  namespaces in `--eval` are also an error.
- A definition may read a name equal to its own (`flushing = flushing`): a
  back-reference resolves as a signal, not another expansion — self-aliases
  work, and definition cycles (`a = b`, `b = a`) terminate instead of
  recursing forever.

## Expression language

From tightest to loosest, operators bind in this order. Unary negation, multiplication and remainder, addition and subtraction, comparison, boolean AND and OR (equal precedence, left to right), temporal delay and windows, sequence, implication. Parenthesize mixed expressions.

| Syntax | Meaning |
|--------|---------|
| `a && b` / `a \|\| b` / `!a` | Boolean composition (any nesting, parentheses) |
| `a -> b` | first `b` after each `a` (non-overlapping FIFO pairing) |
| `a ->N b` | `b` exactly N cycles after `a` |
| `a --N b` | `b` within N cycles **after** `a` (a is the origin; matches a) |
| `a N-- b` | `b` within N cycles **before** `a` (matches a) |
| `a N--M b` | `b` within `[N before, M after]` `a` — two-sided window (matches a) |
| `a ~> b` | every `b` after `a` (overlapping) |
| `a ~~ b` | interval from `a` to `b` (emits a range) |
| `a |-> b` | `a` implies `b` in the same cycle |
| `a >>N b` | pipeline sequence: `a`, then `b` after N cycles |
| `sig[N]` | `sig` true for N consecutive cycles |

Value comparisons bind tighter than `&&`/`||`; operands are signals or
integer literals (decimal or `0x` hex):

A signal operand is a *name*: letters, digits, `_`, `.` (which carries a
namespace, as in event-set references like `Cache.miss`) and `/` — a flat export
such as an ILA VCD names every variable by its path inside its single scope
(`ddr3/state`, `soak/errors`), so the slash is part of the name and needs no
escaping.

| Syntax | Meaning |
|--------|---------|
| `a == b` / `a != b` | integer equality / inequality |
| `a < b` / `a <= b` / `a > b` / `a >= b` | integer comparison |

    pulse property --scope '*icache' \
        --eval 'io_top_req_valid && io_top_req_bits_addr >= 0x80000000 && io_top_req_bits_addr < 0x88000000'

Comparisons read multi-bit signals as unsigned integers; X/Z values make the
comparison false for that cycle. Composite boolean expressions are usable as
operands too (0/1).

Standard-library functions: `rise`/`fall`/`stable` are functions written in
the temporal language itself — the evaluator knows no built-in functions
for them. `change` and `is_x` are **built-ins**: `change` compares the
operand's **full value** against the previous cycle (multi-bit signals toggle
correctly, unlike the bit-level MSB semantics of `rise`/`fall`); `is_x`
reports cycles where the operand's value is unknown (X/Z), which comparisons
(`==`, `!=`) treat as false and are otherwise invisible in the event domain.
`is_x` makes X visible: `is_x(data) ->1 resp_valid`, `is_x(a) || change(b)`.
Boolean subexpressions are never X, so `is_x(a && b)` is
constantly false.

| Function | Meaning |
|----------|---------|
| `rise(sig)` | `!sig ->1 sig` — rising edge |
| `fall(sig)` | `sig ->1 !sig` — falling edge |
| `stable(sig)` | `(sig ->1 sig) \|\| (!sig ->1 !sig)` — no change |
| `change(sig)` | value differs from the previous cycle (any edge) |
| `is_x(sig)` | value is unknown (X/Z) that cycle |

    pulse property --scope '*icache' \
        --eval 'rise(io_top_req_valid && io_top_req_ready)'

Use `fire(valid, ready)` for a transfer and `blocked(valid, ready)` for backpressure. To attribute stalls, encode priority explicitly, e.g. `busy = stall && fu_busy`, `dep = stall && !fu_busy && waiting`, `other = stall && !fu_busy && !waiting`. Check the three counts sum to `count(stall)`. Counting overlapping raw causes separately answers a different question.

Before the window start there is no history: the `->n` lookback is false,
so `rise`/`fall`/`stable` do not fire on the very first cycle, and `change`
has no previous value there. `rise(x)` fires on the cycle when `x` turns
true. A folded constant (never toggles) reports **0 change matches** — the
cheap way to spot impl-constant nets in ILA exports.

All temporal operators are composable: `miss ->3 (resp && !err)`, `(a -> b) && c`.

The window operator has one origin semantics: `a --N b`, `a N-- b` and
`a N--M b` are the same operator with `a` as the origin (the match is
reported on `a`'s cycle, and the window may reach into the future — the
window is clipped to the selected cycles). `--N` and `N--` are
shorthand for `0--N` and `N--0`.

## From events to latency distributions

A script can name intermediate results. Here `req` and `rsp` are one-cycle transfers.

    tx = pair(req, rsp, req_tag, rsp_tag)
    delay = duration(tx)
    p99 = percentile(delay, 99)
    per_tag = mean(group_by(delay, req_tag))
    payloads = sample(tx, req_tag, at_end(rsp_tag))
    orphan = unpaired_ends(rsp, tx)

Try the reversed-reply fixture from the repository root. It yields delays of 2 and 4 cycles in completion order, a mean of 3 and no unmatched requests.

    pulse --wave crates/pulse/cli/tests/reversed.vcd property \
        --event 'tx = pair(req, rsp, req_tag, rsp_tag)' tb T \
        --eval 'histogram(duration(T.tx))' --eval 'mean(duration(T.tx))' \
        --eval 'count(unpaired_starts(req, T.tx))' --json

- `pair(start, end, start_key, end_key[, clear])` keeps a FIFO per unsigned key. Each end consumes one start. Starts enqueue first, so a same-cycle pair has duration zero. Unknown keys never match. A true `clear` drops every pending start and suppresses both events that cycle. All queues start empty at the window boundary.
- `starts(tx)` and `ends(tx)` turn intervals into chronological events. `unpaired_starts(req, tx)` and `unpaired_ends(rsp, tx)` include any original events without a partner, including cancellations and window cuts. Check reset and window edges before reporting a lost transaction.
- `filter(tx, req_tag == 3)` tests the start and retains the complete interval. `duration(tx)` gives end cycle minus start for `pair` or `~~` intervals. `sample(event_or_interval, field, ...)` reads fields at the start unless wrapped in `at_end(field)`. Signals are unsigned up to 64 bits, predicates are 0/1, and unknown samples are JSON `null`.
- `count(input)` counts events, intervals or rows. `sum`, `min`, `max`, `mean`, `percentile(input, p)` and `histogram(input[, width])` consume durations or single-field samples. Percentiles use nearest rank with integer p from 0 to 100. Histogram keys are lower bounds, with positive width defaulting to 1. Wrap the input in `group_by(input, key)` to reduce per start key. Unknown keys form a null group.
- Numeric reductions reject unknown samples. Empty counts and sums are zero, empty histograms are `{}`, and other empty reductions are `null`. `--max` limits displayed rows and is rejected for reductions. Use `count(...)` and `sample(...)` inside structured queries in place of the legacy flags.

## Time windows and search speed

- Combine related outputs in one program. The evaluator shares signal masks, computed columns and paired intervals across outputs within one window. Batch keeps the waveform, loaded signals and the most recent clock table between commands. Raw tick and nanosecond lookups skip clock construction.
- Counts and numeric reductions consume records incrementally. Exact percentiles keep numeric values, histograms keep bins, and grouping keeps one accumulator per key. Signal columns and paired intervals still use memory proportional to the selected window.

- `--cycles FROM-TO` selects a window of **cycles** (posedge-clock counts), not
  ticks: `0-100`, `500-`, `-100`, or omitted for the full trace. The end is exclusive. A window
  entirely past the trace end is an **error** (not silent empty matches) —
  e.g. `--cycles 1326400-1326542` on a 663271-cycle dump fails with
  "empty window".
- Prefer a strong `--cycles` window over `--max`: evaluation scans the whole
  window, so a narrow window is the primary speed lever. `--max` only truncates
  the output afterwards; it does not speed up the search.
- `value --at` takes ticks with optional units: `100`, `200-400`, `100-`
  (open-ended, clamped to the last tick), `-100` (from start), `~N` (last N
  ticks), or a comma-separated mix. `200-400` emits one row per tick in the
  range.
- **Unit suffixes on `--at`**: `100c` = the 100th cycle (posedge-clock count,
  resolved through the same TimeBase as `--cycles`; errors when past the
  trace), `100t` = tick 100 (same as bare `100`), `100ns` = absolute time in
  nanoseconds (converted via the dump's timescale, rounded down). Ranges and
  `-`/`~` forms stay in ticks.
- **`--at 'match(EXPR)'`**: sample at every tick where the event fires — the
  full expression language is available (`&&`, `->`, windows, `rise`/`fall`,
  `is_x`):

      pulse value --at 'match(flushing)' --signals redirect_bits,ex_pc --radix hex

  The scan covers the whole trace (no `--cycles` on `value`); expression
  signals are resolved in the same scope and need not be listed in
  `--signals`. Event-set references are not available here (no `--event`).
- `property --sample NAME` (repeatable) appends a per-match value column,
  single `--eval` only: signal names sample width-aware (radix via `--radix`,
  default `hex`); computed numeric values render in decimal and predicates render as 0/1
  (e.g. `--sample 'pc == 0x8000'`). X/Z samples render `?`. Mutually
  exclusive with `--count`; combines with `--cycles`/`--max`.
- `value --changes` (mutually exclusive with `--at`) scans the whole trace and
  emits **one row per tick where any requested signal's value differs from the
  previous tick** (the first tick always appears: initial state). Multi-signal
  rows stay aligned, so change sets can be diffed across signals — e.g. two nets
  with identical toggle history, or a folded constant (only the initial row).
  Combines with `--signals` and `--radix`.
- `value --at -N` means **from the start** (`0..=N`), NOT "last N ticks" — the
  same convention as `--cycles -N` (first N cycles). Use `~N` for the tail:
  `--at ~100` samples the last 100 ticks.
- `--cycles ~N` selects the **last N cycles** (e.g. `--cycles ~50` scans the
  final 50 clock edges).
- `--wave` is a global option: it may appear before the subcommand
  (`pulse --wave F info`) or after it (`pulse info --wave F`).
- `value --radix <bin|hex|dec|oct>` renders multi-bit signals in the chosen
  radix (default `bin`, the original behavior). E.g. `--radix hex` prints
  `io_top=80010eec` instead of a 32-bit 0/1 string. One-bit signals are
  unaffected (always 0/1). Works for both JSON and text output; X/Z values or
  vectors wider than 64 bits fall back to binary.

## Batch scripts (many queries, one process)

Use a single `eval` with several `emit` statements or repeated `--eval` arguments
when statistics share a source. Pulse evaluates matching projections and common
`map`, `filter` and `scan` prefixes once. A filter before a scan changes which rows
update its state. Keep the intended order even when that creates a separate branch.

Use `batch` for several requests against one open waveform. Pulse reuses the last
compiled program when definitions and output expressions match. The last window's
masks and intervals can be reused when the clock, bounds and resolved signal map
match. Scans and reductions start fresh on every request.

    pulse batch --wave trace.fst script.ppl      # script file
    pulse batch --wave trace.fst - <<'EOF'        # stdin
    property --scope TOP.NzeaTile.core --eval io_dbus_req_valid --count
    value --scope TOP.NzeaTile.core --at 603c --signals io_dbus_req_bits_addr --radix hex
    property --scope TOP.NzeaTile.core --eval io_dbus_req_valid --sample io_dbus_req_bits_addr --cycles 0-1000
    EOF

- One command per line; **syntax identical to the CLI** (quotes group words).
  Blank lines and `#` comments are skipped.
- Keep stdin open with `pulse --json --wave trace.fst batch -` for a live session.
  Each command runs and flushes its output before the next line is read. EOF ends
  the session. Event bindings are local to each query. Only one batch at a time
  can read stdin. With `--keep-going`, watch stderr for failures that produce no
  JSON result.
- A newly requested signal can require an FST scan. Group related queries so
  they load their signals together. Use `PULSE_PROFILE=1` for stage timings in
  nanoseconds on stderr. On a plan miss, `compile` includes `parse` and `expand`.
- Errors stop the script (shell-script semantics) and the exit code is
  non-zero; `--keep-going` runs everything and still reports failure.
- Command echo (`> cmd`) goes to **stderr**; stdout carries only command
  output, so `--json` sessions are pure NDJSON (`| jq` works).
- `--wave` is session-level (not per line); inline `--json` is allowed and
  overrides the output format for that line only. `diff` works inside a
  script too (it takes `--wave-a`/`--wave-b` on its own line).

## Plotting (SVG output)

`plot` renders a waveform window as an SVG document — for humans, commit
messages, or docs. The default x axis is the cycle domain (posedges of
`clock`, or every time-table entry when the scope has no clock, e.g. ILA
exports):

    pulse plot --scope <SCOPE> --signals a,b --cycles FROM-TO \
        --mark 'rise(a && b)' --out window.svg

For a raw-tick window (e.g. a course VCD whose clock is named `clk`), use
`--at` instead of `--cycles`:

    pulse plot --wave dump.vcd --scope alu_test --signals ALUop,A,B,Result \
        --at 5330-5410 --px-per-sample 6 --out alu_add.svg

- `--signals` is comma-separated; each signal gets one row (top to bottom).
- `--cycles` narrows the window (default: full trace); x axis = cycle index,
  with the tick underneath each axis label.
- `--at FROM-TO` narrows a tick-domain window instead; x axis = raw tick, and
  the axis labels ticks only. It conflicts with `--cycles`.
- `--px-per-sample` sets the horizontal spacing (default 8). Raise it for wide
  windows, lower it when a small window is embedded at a fixed page width.
- `--mark EXPR` is repeatable: each expression's matches are drawn as dashed
  vertical lines (point events) or translucent bands (interval `~~` events),
  each in its own color with a top-left legend. Same expression language as
  `--eval`.
- Waveforms are step polylines; `X/Z` samples render as a translucent band
  (the line breaks across it); multi-bit vector values are labeled in hex when
  the value run is wide enough for the text, so dense windows do not overlap.
- `--out FILE` writes the SVG to a file (default: stdout). Zero dependencies —
  the SVG is hand-generated, so it renders anywhere and has no image stack.

## Diffing two waveforms

Choose alignment in the script. `diff` supplies both inputs and accepts the same `--event SOURCE SCOPE NAME` bindings as `property`. Each wave resolves its own top scope by default.

    pulse diff --wave-a crates/pulse/cli/tests/reversed.vcd \
        --wave-b crates/pulse/cli/tests/retimed.vcd \
        --event 'requests = sample(req, req_tag)' tb T \
        --eval req --eval T.requests --eval 'sample(rsp, 1)' --json

- `--signals a,b` and plain event `--eval` compare by cycle over the common prefix. Here `req` first differs at cycle 0. Expression references load automatically.
- `sample(...)` and `duration(...)` compare rows by zero-based ordinal, ignoring timestamps. Here both request sequences carry 3 then 4, while the second response is missing on B. A missing row or any unknown field counts as a difference. Comparison stops reporting at the first difference per query and does not resynchronize.
- To ignore extra stalls, define `commits = sample(fire(valid, ready), pc, inst)` in the retirement module's vocabulary and compare `--eval Retire.commits`. Include only fields meaningful at every chosen event. For timing analysis, also compare the plain transfer event. Choose windows that contain corresponding transactions on both sides.
- JSON `sequences[]` includes `rows_a`, `rows_b`, `fields` and `first_divergence`. A mismatch carries `index` and both rows with their original cycles and ticks. An absent side is `null` with `reason` set to `missing_row`.

## RTL event model

For synchronous RTL, the default mental model is one evaluation per clock
cycle:

    pulse property --scope <SCOPE> --on "posedge clock" --eval "<cond>" --cycles FROM-TO

`--eval` is repeatable: each expression becomes one column of a union table
(rows are time segments partitioned by all match endpoints, cells are 0/1),
so several events can be aligned cycle-by-cycle in a single scan:

    pulse property --scope '*icache' \
        --eval 'io_top_req_valid && io_top_req_ready' \
        --eval 'io_top_resp_valid' \
        --cycles 0-3000

`--count` prints match counts instead of ranges (single `--eval`: one number;
multiple: an expr/count table). It is mutually exclusive with `--max` and
counts **all** matches in the window, so it is the cheap way to quantify an
event (e.g. cross-checking `stat_*` counters).

`--on` defaults to `posedge clock`; only `posedge` is supported for now.
When `--on` is **not** passed explicitly and the scope has **no clock
signal** (e.g. ILA VCD exports, whose timestamps are sample indices), every
time-table entry is treated as one cycle — `--cycles` and all matches are
sample indices, and `change`/`rise`/`fall` compare adjacent samples. Passing
`--on` explicitly still errors on a missing signal.

Temporal operators such as `->` and `~~` do their own pairing; they are not
`change`-style edge scans.

## JSON and diagnostics

Every command supports `--json`:

- `info`: `time_scale`, `time_start`, `time_end`, `top_scopes`
- `scope`: tree nodes `{name, depth, expanded?}` or flat `{path}` list
- `signal`: `{scope, signals: [{name, width, vector}]}`
- `value`: `{scope, signals, samples: [{time, <sig>: value, ...}]}`
- `property` with any row or reduction query returns `{from, to, results}`. Each result has `expr`, full `count`, and either `fields` with `rows` of `{from, to, values}`, a reduced `value`, or `groups` of `{key, count, value}`.
- `property` (single event `--eval`): `{from, to, total_cycles, max?, matches: [{cycle, tick} | {from: {cycle,tick}, to: {cycle,tick}}]}`
  — every match carries **both time domains**, so consumers never convert.
- `property --sample`: additionally `samples: [{cycle, tick, <name>: value, ...}]`
  (values in the `--radix` format, `"?"` for X/Z).
- `property --count` (single `--eval`): `{from, to, total_cycles, count}`
- `property` (multiple `--eval`): `{from, to, total_cycles, max?, columns: [{name, matches}]}`
- `property --count` (multiple `--eval`): `{from, to, total_cycles, columns: [{name, count}]}`

All time-based commands share one TimeBase: `--cycles` numbers, `--at Nc` and
`property` matches are the same cycle domain (Nth posedge of `clock`); ticks
are the raw waveform timestamps (`value` samples and `--at` bare numbers).
Text output renders the cycle; `--json` adds the tick on every match.
When the scope has no clock signal, a cycle *is* a time-table entry — the two
domains collapse, which is the ILA-export convention.

## Recovery patterns

- If a command fails with a name error, switch to discovery: `scope`, then
  `signal --scope`, then rerun in one naming mode.
- If a query returns empty, check the window (`--cycles` vs actual trace
  bounds from `info`), check the scope (tree vs flat naming), and verify the
  signal names with `signal`.
- If an `--event` source is not found, it is treated as an inline definition
  and fails with `expected 'name = expr'` — pass the correct relative path.

## Nzea project specifics

- Waveforms come from the FPGA xsim scenarios (`just fpga sim <name> ... wave`
  writes `<name>.vcd` in the run directory) or from remu at `../remu/target/trace.fst`
  (usually already set as `NZEA_TRACE_FST`).
- An on-board capture (`build/fpga/<board>/<isa>/vivado/capture.named.vcd`) is a
  flat export: query it with `--scope dut` and the path names, e.g.
  `pulse property --scope dut --eval 'ddr3/state == 25' --count`.
- Event files live next to their modules: `crates/rtl/cache/src/cache.pulse` covers both caches; the core's are one
  per module — `crates/rtl/core/src/front/fetch.pulse`, `crates/rtl/core/src/middle/issue.pulse` (use `issue-legacy.pulse` for old ISU traces),
  `crates/rtl/core/src/middle/retire.pulse`, `crates/rtl/core/src/back/uop.pulse`,
  `crates/rtl/core/src/back/int/branch.pulse`, `crates/rtl/core/src/back/mem.pulse`. Signals in those files are
  relative to the scope you bind with `--event`.
- The binary is `target/release/pulse_cli`, repo-root relative — nothing puts a `pulse` on `PATH`, and a stale
  binary is *silent*: it rejects what the source accepts (a flat export's `boot/bootState` inside `--eval` or
  `--at match(...)` needed the binary from `18156e3` onwards; before it, the expression failed with
  "unexpected trailing input"). Build it as part of the invocation — the build is incremental and
  near-free, so there is no reason to trust an old one:

      nix develop --command bash -c 'cargo build --release --quiet -p pulse_cli && target/release/pulse_cli <args>'
