# Cross-language program comparisons

Fifteen full ports run the same records and streaming CLI observations.
Seventeen focused probe entries isolate decisions such as lending, exact
write progress, and device residency. Start with the program that exercises
the behavior in question, then read the [comparative evidence](contracts.md)
alongside the [Vero specification](../docs/spec/README.md) and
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

Each record is `key=value` followed by LF. Keys contain one or more ASCII
letters, digits or underscores. Values contain printable ASCII, including
spaces and additional equals signs. The [reference parser](rust/src/records.rs)
caps input at 1 MiB and reads at most one extra byte to detect overflow.
The CLI reports parse errors on stderr. [Cases](cases.json) define
bytes, exit status and JSON fields, including a closed stdout socket.
The pipeline cases track scratch reuse, refused item identity, short writes,
and completion retry. The [streaming processor](../docs/specimens/streaming-processor/README.md)
is a separate Vero program with its own fixture.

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
| [Stencil](probes/stencil/README.md) | Swift/Metal dependent passes over private buffers, checked against a scalar loop. |
| [Text write](probes/text-write/README.md) | Byte writer failure inside a UTF-8 scalar. |
| [Valen](probes/valen/README.md) | Owned selection/refusal and scalar writer progress. |

## Compare by workload

| Vero program | Related evidence |
|---|---|
| [JSON route codec](../tests/fixtures/json_codec/codec.vro) | [Updating a route without rebuilding it](contracts.md#updating-a-route-without-rebuilding-it) |
| [Fixed-page parser](../docs/specimens/fixed-page/README.md) | [Retained rows and source validity](contracts.md#lazy-selection-and-retained-rows) |
| [Log aggregator](../docs/specimens/log-aggregator/README.md) | [Writer progress](contracts.md#writer-progress-invariants-and-native-schedules) and [batch recovery](contracts.md#stored-runtime-policy-composition). The [text, set, and environment suite](../tests/text_set_env.rs) checks, runs, and builds the full log aggregator on macOS arm64, verifies its native output and invalid-UTF-8 error path, and the [KV server suite](../tests/kv_server.rs) verifies its Gate 2 overlapping-insert rejection witness. |
| [Request arena](../docs/specimens/request-arena/README.md) | [Refusal and ownership](contracts.md#actual-owner-refusal) |
| [Streaming processor](../docs/specimens/streaming-processor/README.md) | [Returning-filter controls](contracts.md#rust-nll-and-the-returning-filter) and [synchronous providers](contracts.md#synchronous-event-composition). Vero's [file I/O regressions](../tests/io.rs) exercise the cross-module line scan and exact writer progress. The [Gate 3 suite](../tests/scope_gate3.rs) checks, runs, and builds the full processor on macOS arm64 and executes the built binary. It also verifies EOF and rejects a retained line view and an overlapping input-region capture. |
| [Physics table](../docs/specimens/physics-table/README.md) | [Generic checking and layout](contracts.md#generics-lending-callables-and-erasure). The [compute foundation](../tests/compute_foundation.rs) and [compute](../tests/compute.rs) suites qualify `portable fn`, `comptime`, `Transfer`, `std.compute`, and the full physics-table specimen (including its early-`push` column-loan rejection witness) on macOS arm64. |
| [GPU transpose](../docs/specimens/gpu-transpose/README.md) | [Placement and completion](contracts.md#concurrency-compute-and-targets). The [Gate 4 suite](../tests/gpu_gate4.rs) qualifies `kernel[gpu] fn`, `std.gpu`, workgroup uniformity, cross-lane race rejection, lexical quiescence, and the full gpu-transpose specimen natively on Apple Silicon Metal (macOS arm64) with all README negative controls. |
| [KV server](../docs/specimens/kv-server/README.md) | [Package organization](contracts.md#build-and-module-organization), [erased dispatch](contracts.md#generics-lending-callables-and-erasure), and [hosted task lifecycles](contracts.md#concurrency-compute-and-targets). On macOS arm64 with LLVM 23, the [KV server suite](../tests/kv_server.rs) qualifies all three packages (`checksum`, `storage`, and `server`) across `check`, `test`, `run`, and `build` (default workers and `VERO_WORKERS=1`), cancellation waking a parked receiver with an outer sender live, and all three README rejection witnesses; focused suites also cover [bounded channels](../tests/mutex_channel.rs), [erasure](../tests/erasure.rs), [FFI](../tests/ffi.rs), and [text/storage](../tests/text_set_env.rs). |

## Select reference models

For ownership and views, compare Hylo's scoped projections, Mojo 1.x origins,
Rust loans, Swift 6.2 non-escapable spans, and Goose's draft root and storage
rules. Bend 2 isolates reusable versus affine values. For runtime and target
boundaries, compare Zig's explicit resource policy, Go's concurrency model,
and C++/CUDA's launch and completion contracts.
[Contract analysis and primary sources](contracts.md) · [December 2026 research review and compiler controls](research-2026-12.md)

## Standard library organization

This is an API comparison, not a benchmark or a claim of equivalent coverage.

| Reference | What Vero should borrow | What Vero should keep distinct |
|---|---|---|
| [Go 1.26 `os`](https://pkg.go.dev/os@go1.26.0) and [`io/fs`](https://pkg.go.dev/io/fs@go1.26.0) | Small stream interfaces and a clear distinction between host files and an abstract filesystem. Errors retain the operation and path so a CLI can explain a failure. | Vero's `std.fs` is the host filesystem, not Go's `io/fs`. Keep typed failures and dependent views at its stream boundaries. |
| [Rust 1.96 `std::fs`](https://doc.rust-lang.org/1.96.0/std/fs/) and [`read_dir`](https://doc.rust-lang.org/1.96.0/std/fs/fn.read_dir.html) | Separate streams, files, paths, and child processes. Give callers a directory cursor so they can stop before allocating a whole listing. Keep raw OS names representable on a lower-level route. | Vero's text path helpers return views with explicit backing, and its high-level filesystem calls take UTF-8 paths. Do not pretend UTF-8 covers every OS filename. |
| [Mojo library index](https://mojolang.org/docs/std/) and [`algorithm`](https://mojolang.org/docs/std/algorithm/) | Keep reusable algorithms, SIMD, math, memory, and GPU utilities close to the host library. Write algorithms and adapters in the language when they need no compiler privilege. | Use Vero's existing scoped traversal and checked views instead of adding a second iteration or origin model. |
| [Zig 0.15.2 `Child`](https://github.com/ziglang/zig/blob/0.15.2/lib/std/process/Child.zig) | `Child.run` makes the output cap and allocator visible. Document both the resource bound and what happens to the child on failure. | Keep a bounded hosted convenience and an explicit override rather than requiring allocator plumbing for every call. |

The [Vero module map](../docs/stdlib.md) is the authority on import paths.

Vero's text-first read follows the naming of [Mojo's `FileHandle`](https://mojolang.org/docs/std/io/file/FileHandle/):
`read` returns text and `read_bytes` returns raw bytes. [Python 3.12 streams](https://docs.python.org/3.12/tutorial/inputoutput.html#reading-and-writing-files)
also default to text, but Vero fixes the encoding to UTF-8 and preserves line
endings on whole-file reads. [Rust's `fs::read`](https://doc.rust-lang.org/1.96.0/std/fs/fn.read.html)
and [Go's `os.ReadFile`](https://pkg.go.dev/os@go1.26.0#ReadFile) return bytes.

For an append-only journal, Vero's `File.open_append` corresponds to Rust's
[`OpenOptions::append(true)`](https://doc.rust-lang.org/1.96.0/std/fs/struct.OpenOptions.html#method.append)
with `create(true)`. Neither API turns a multi-write record into an atomic unit.
Vero's `File.sync_all` requests [POSIX.1-2024 `fsync`](https://pubs.opengroup.org/onlinepubs/9799919799/functions/fsync.html)
on the open descriptor. This separates synchronization of the file from
synchronization of the directory that names it.

The [hosted tests](../tests/stdlib_modules.rs) exercise a command that exceeds
its combined capture cap and a listing that runs over its entry limit.
Like Rust's `ReadDir`, Vero's `std.fs.entries` advances a directory cursor
one entry at a time. Rust yields owned `DirEntry` values with OS-native names;
Vero lends a UTF-8 name only for the visit. Go's
[`File.ReadDir(n)`](https://pkg.go.dev/os@go1.26.0#File.ReadDir) resumes in
directory order too, but returns a slice of up to `n` entries when `n > 0`.
The [Vero cursor test](../tests/dir_entries.rs) stops at the first match and
resumes on the same cursor without collecting a listing. The
[process stream test](../tests/process_stream.rs) writes and inspects both
pipes through an imported helper. It compares the result with bounded
capture and direct redirection: capture retains both outputs, and direct
redirection does not expose bytes to a visitor.

## Evidence limits

Shared passes establish the recorded adapter observations. Focused probes
qualify only their recorded routes. Goose is a draft source review. The Swift
port uses a separate toolchain from the Swift 6.2 language comparison, and the
C++23 port exercises CPU code. Native OOM and disposal of a held success
resource during failed completion remain outside the shared cases.
[Evidence boundaries](contracts.md#scope-and-evidence-boundaries)
