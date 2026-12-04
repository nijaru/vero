# Cross-language program comparisons

Fifteen full ports run the same records and streaming CLI observations.
Seventeen focused probe entries isolate decisions such as lending, exact
write progress, and device residency. Start with the program that exercises
the behavior in question, then read the [comparative evidence](contracts.md)
alongside the [Vero V2 specification](../docs/spec/README.md) and
[standard library reference](../docs/stdlib.md).

## Run the comparisons

From the repository root, use Python 3.12+ (or uv) and the tools listed in
each selected project's guide. Each `build.sh` produces an executable or
documented runtime launcher in the runner's temporary directory.
Missing tools or failed builds fail the run.

```sh
uv run comparisons/run.py
uv run comparisons/run.py --generated
uv run comparisons/run.py --language rust --language ocaml --generated
uv run comparisons/run.py --list
uv run -m unittest discover -s comparisons -p 'test_*.py'
```

The default run uses 37 fixed cases. `--generated` adds eight framed
inputs covering empty and all-rejected streams, intermediate drains, changed
selection, and an accumulated sum wider than a byte. Use `--case ID` to
narrow a run or `--binary /absolute/program` to check an existing build.
The probe guides provide their own commands.

Run the separate symbolic writer check with Python and the `z3` executable
on PATH. It checks a transition model under stated assumptions.
[Writer model and native controls](contracts.md#writer-progress-invariants-and-native-schedules)

```sh
python3 -B comparisons/check_writer_progress.py
```

## Common executable boundary

| Command | Observation |
|---|---|
| `records FILE` | Print the count and each key, one per line. |
| `query FILE KEY` | Print the first matching value plus LF. A miss returns status 3. |
| `recover FILE` | Read key `a`, end the view, recover the input owner, replace byte 2 with `n`, and reparse the `a=old\n` fixture. |
| `pipeline CASE` | Read framed input from stdin and print a JSON object derived from observed state. |

The [records guide](../examples/README.md#records-parser-and-queries) owns
the input grammar. The CLI adapter caps records at 1 MiB plus one sentinel
byte and uses stderr for parse diagnostics. [Cases](cases.json) define
bytes, exit status and JSON fields, including a closed stdout socket.
The [streaming specimen](../docs/specimens/streaming-pipeline/README.md)
defines the reusable scratch buffer, bounded store, short writer, actual
refused lease identity, and separate completion retry.

## Read the implementations

All 15 ports have recorded passes for 37 fixed plus eight generated cases
on macOS arm64. Each guide records the toolchain, build route and focused
limitations. The Gleam and Elixir routes use BEAM launchers.

| Full port | Where to look |
|---|---|
| [Rust](rust/README.md) | Static loans and Drop. Stable inline processing and the opt-in Polonius returning filter. |
| [OCaml](ocaml/README.md) | Module signatures, a source functor, result binding and scoped release. |
| [Go](go/README.md) | Interfaces, method values, per-item defer and exact acceptance counts. |
| [Zig](zig/README.md) | Structural specialization, explicit allocator and cleanup, caller-disciplined slices. |
| [C++23](cpp/README.md) | Move-only RAII, typed refusal, shared backing and generation-checked views. |
| [Swift](swift/README.md) | Noncopyable resources, ARC/COW backing and runtime view checks. |
| [Mojo](mojo/README.md) | Origins, nominal traits, movable resources and runtime pool exclusion. |
| [Haskell](haskell/README.md) | Typeclasses, returning filters, scoped IO and GC-retained mutable views. |
| [Odin](odin/README.md) | Polymorphic procedures, allocator context, defer and manual ownership. |
| [Gleam](gleam/README.md) | Typed BEAM modules, ETS-backed logical resources and explicit cleanup. |
| [Elixir](elixir/README.md) | Tagged errors, logical resources and `try/after` cleanup. |
| [Koka](koka/README.md) | Effect-polymorphic callbacks, scoped cleanup and reference-cell storage. |
| [Pony](pony/README.md) | Actor-local aliases, capability-restricted references and runtime lease guards. |
| [Roc](roc/README.md) | Explicit state threading and persistent snapshots. |
| [ATS](ats/README.md) | Linear refusal and explicit frame return. Stored rows leak at process exit. |

## Focused probes

These 17 entries run outside the shared CLI runner. Consult each guide for
the executable or checker route, or for the source review in Clean's case.

| Entry | Focus |
|---|---|
| [Austral](probes/austral/README.md) | Linear owners, constrained refusal and progress/retry. |
| [Bend 2](probes/bend/README.md) | Affine `Type`, reusable `Data` and kind-generic refusal. |
| [Callbacks](probes/callbacks/README.md) | Enum and erased providers, refusal identity and caller scratch refill. |
| [Clean](probes/clean/README.md) | Source-only note on uniqueness and destructive update. |
| [Fields](probes/fields/README.md) | Render and align a complete tag field before publishing it. |
| [Granule](probes/granule/README.md) | Graded reuse and linear selection/refusal. |
| [Histogram](probes/histogram/README.md) | Swift/Accelerate and Metal histogram accumulation. |
| [Hylo](probes/hylo/README.md) | Scoped projection, conflicting access rejection and frontend-only refusal. |
| [Lean](probes/lean/README.md) | Actual-cell refusal, reusable values and persistent array snapshots. |
| [Linear Haskell](probes/linear-haskell/README.md) | Linear arrows and list elements, reusable scalars and refused owner return. |
| [Palette](probes/palette/README.md) | Snapshot a lookup table and test target-local access after transfer. |
| [PGM](probes/pgm/README.md) | Wuffs split/resume, unread input and closed-source truncation. |
| [Policies](probes/policies/README.md) | Interleaved batch recovery, stored policies and sticky flush failure. |
| [Reduction](probes/reduction/README.md) | Floating-point grouping that changes a threshold decision. |
| [Stencil](probes/stencil/README.md) | Vero CPU control and Swift/Metal dependent passes in private buffers. |
| [Text write](probes/text-write/README.md) | Byte writer failure inside a UTF-8 scalar. |
| [Valen](probes/valen/README.md) | Owned selection/refusal and scalar writer progress. |

## Compare by workload

| Caller change | Where to compare |
|---|---|
| Return a selected frame, then retry after a rejection | [Returning filter](contracts.md#rust-nll-and-the-returning-filter) |
| Reload a document or edit a query while retained results survive | [Reload](contracts.md#native-reloadcache-controls), [lazy preview](contracts.md#lazy-selection-and-retained-rows) |
| Resume a partial write and handle a separate flush failure | [Writer invariants and schedules](contracts.md#writer-progress-invariants-and-native-schedules) |
| Skip a rejected log file or continue an interrupted policy batch | [Batch and policy controls](contracts.md#stored-runtime-policy-composition) |
| Open up a handler registry to independent providers | [Synchronous event composition](contracts.md#synchronous-event-composition) |
| Keep intermediate device storage across passes | [Compute and targets](contracts.md#concurrency-compute-and-targets) |

## Select reference models

For a design question, start with the [evidence by axis](contracts.md) and
follow its local controls and upstream sources. Use a matched caller and
compare what it can retain, reuse or recover. [Jai](jai/README.md) adds a
source-only Campfire review and documents the separate prebuilt binary route.

## Evidence limits

A shared pass establishes adapter observations for the recorded routes.
The runner does not inject native OOM or exercise destruction of a held success
resource during failed completion. Focused passes apply only to their own
routes. The full intended V2 pipeline, general soundness, durable output,
and authoring or performance comparisons remain outside these results.
[Evidence boundaries](contracts.md#scope-and-evidence-boundaries)
