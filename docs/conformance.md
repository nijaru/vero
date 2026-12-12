# Verification

> **Paused V1 prototype documentation — superseded by [Clean-Slate Vero](spec/README.md).**
> V1 sources are preserved in Git history at `3eebd3b`.

This document records commands, test coverage, and platform checkpoints for the
[V1 implemented subset](language.md). All results here apply only to their
recorded V1 routes. Clean-Slate [design witnesses](design-witnesses.md) define
expected outcomes for future qualification.

## Required commands

[Test organization](../tests/README.md) explains suites, fixtures and focused filtering.

Use the latest stable Rust selected by rust-toolchain.toml. Update before qualification;
older-Rust compatibility is not maintained.

```sh
rustup update stable
cargo fmt --all -- --check
rustfmt --edition=2024 --check src/runtime.rs
cargo test --locked --workspace
cargo test --locked --workspace --release
cargo clippy --locked --workspace --all-targets -- -D warnings
clippy-driver --edition=2024 --test --emit=metadata src/runtime.rs -o /tmp/vero-runtime.rmeta -D warnings
```

Native tests need Rust and LLVM 23 via LLVM_BIN_DIR or PATH. Generated programs/runtime
use optimization level 2 in both test profiles. src/runtime.rs is embedded standalone
source; workspace formatting/Clippy do not replace its separate checks. tests/runtime.rs
compiles and executes its allocator/I/O tests.

Exercise the actual records CLI:

```sh
cargo run --locked -- check examples/records/list
cargo run --locked -- run examples/records/list -- examples/records/input.txt
cargo run --locked -- run examples/records/lookup -- examples/records/input.txt mode
cargo run --locked -- test --project examples/records/vero.toml
```

Run `cargo test --locked --test inspect` for declaration and checked expression
inspection. With native tools unavailable, the CLI tests inspect a library with
no `main`, symbolic bounds and binder roles in text and JSON, directory target
routing with per-file import scopes, and renamed re-exports without private fields
or members. They check `--at` results for selected calls, written argument order
and cancelled preparation, and require no partial JSON on failure.
These tests do not qualify stable API artifacts.

The local directory-module route is exercised by
`cargo test --locked --test native project_cli_checks_directory_modules_and_preserves_private_helpers`.
It checks a library directory and runs a separate caller from an unrelated working
directory, then rejects external access to a private helper and an import outside
the explicit source root. `declared_test_modules_run_independently_and_report_failure`
forwards to real `rustc` and counts one runtime compilation for two executed test
targets. It also checks that a later target's failure is attributed to that target
and leaves neither executable nor runtime staging behind. The same fixture
checks that default execution stops after a failed module and that `--keep-going`
reports both execution and source failures, runs later modules, and exits nonzero
with the correct totals. A substring filter skips the broken source and a
case-mismatched filter fails without running a target.
`test_list_previews_manifest_selection_without_loading_sources` checks manifest
order, filtering, target-directory validation, and `--keep-going` rejection.
It lists both malformed source and a module whose `main` would exit nonzero,
so checking or running either would fail the test.
The `project_discovery_` CLI tests cover target-based
manifest lookup, nested boundaries, invalid roots and symlink escapes, and verify
that bad project configuration does not fall back to standalone checking. The
records workload uses separate entry modules and consumes the parser as a named
local project dependency. Its private key helper lives in a second file.

The supplied input exits zero and prints 3, name, mode, limit on separate lines.
The query exits zero and prints cpu plus LF. [The example guide](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/README.md)
owns malformed input, limits, lookup, and statuses. Use independent expected results,
not current compiler output as the oracle. The listing pipes the loaded owner
into the parser. Malformed and missing files must still take the parser and I/O
error paths respectively.

Run `cargo run --locked -- run tests/fixtures/pipe_cleanup.vro` to exercise
cancellation before the receiving call, recovery during argument preparation,
and failure after that call has already consumed its input.

For the text formatting route, run `cargo run --locked -- run examples/fixed-page/diagnostic.vro`.
It exits zero and writes `invalid page at 0x0c: expected 0x50, found 0x0a` plus LF.
The separate [aligned tag example](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/fixed-page/aligned_tags.vro)
checks fixed-width staging and refusal without publishing a rejected field.
Its [comparison](../comparisons/probes/fields/README.md) records exact output
and preparation controls.

Documentation-only changes require review against maintained owners and the offline
local-link/anchor check:

```sh
python3 -B tests/check_docs.py
```

When changing that checker, run `python3 -B -m unittest discover -s tests -p 'test_check_docs.py'`.
These checks do not parse, type-check or execute Vero. Changed runnable examples
require source/CLI checks. For the ownership program in docs/learn.md, run
`cargo test --locked --test native current_ownership_walkthrough_checks_and_runs_from_documentation`;
it checks and runs the actual Markdown program rather than a copied fixture.

Label the version of source snippets used with this record. Changes to claimed
V1 behavior require the affected semantic and native gates. Record checks
that could not run because a tool was unavailable.

## Development-cost measurements

Use this protocol when qualifying a compiler-cost change; it does not add a timing
gate to every semantic edit. The [roadmap](roadmap.md#tooling-and-incremental-builds)
owns the planned implementation work. Measurements below qualify only their named
workloads.

Record exact compiler/source revisions, host/target, Rust/LLVM versions, optimization
and debug settings, cache state, and repeated-run conditions. On a noisy host,
prefer reproducible work counts when they answer the question, and use phase profiles
to locate the work. For latency claims, interleave equivalent baseline and candidate
runs and report the spread; if it obscures the difference, report the result as
inconclusive. A timeout is an incomplete run, not a timing sample or evidence of
a regression. Do not use wall-clock thresholds in correctness tests.

Measure separately:

- Source checking and diagnostic latency, without native tool invocation.
- Clean native builds, warm unchanged builds, small body edits, and public-interface
  edits. Name which artifacts were reused and which work was repeated.
- Runtime compilation, MLIR lowering, LLVM optimization, and native linking.
- Peak memory, retained artifact/cache bytes, and generated code size; distinguish
  the Rust compiler workspace's build artifacts from artifacts of Vero programs.

Use the real records entry points plus bounded type-DAG and generic-instance scaling
cases. Vary source/type sharing and instance count rather than only input byte count.
Compare the same observable behavior across proposed development/optimized settings;
faster builds do not justify omitted checks, changed cleanup, or weaker arithmetic.
Cache qualification also covers invalidation, incomplete entries, concurrent builds,
and existing-output preservation on failure. Report latency and storage improvements
together with runtime or debugging regressions; do not infer a general language-speed
ranking from one workload.

### Installed CLI authoring workflows

At `1a1bf1f` on macOS arm64 (Apple M3 Max, Rust 1.100.1, LLVM 23.1.6),
`cargo install --locked --offline --path .` into a fresh install root and
Rust target directory took 23.9 s with dependencies already in the Cargo
cache. The installed release CLI operated on copies of the records and
[grayscale](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/pgm-inspect/README.md) projects outside the compiler
source tree. One warm-up per project preceded seven fresh copies, alternating
project order. Vero does not reuse build artifacts across invocations. These
are medians and ranges in milliseconds; native code used the default `-O2` path.

| Operation | Records | Grayscale |
|---|---:|---:|
| Format check | 6.8 (5.5–12.1) | 5.9 (4.9–7.1) |
| Library inspection | 29.5 (28.8–30.8) | 44.1 (43.7–45.2) |
| Check manifest entry | 30.9 (30.6–31.9) | 50.0 (49.7–50.6) |
| First build | 470.6 (468.0–481.7) | 516.3 (513.1–522.6) |
| Unchanged rebuild | 498.1 (490.6–511.4) | 542.6 (539.7–555.3) |
| Project test | 745.0 (711.9–1018.9) | 776.6 (731.3–917.3) |
| Run after a body edit | 767.1 (726.0–967.2) | 814.2 (761.8–992.2) |
| Run after an API rename | 759.6 (726.2–970.5) | 804.9 (768.3–811.4) |

Body edits changed a report label or added a heading. After each rename of
`parse` or `analyze`, the checker rejected the stale caller. Updating the
consumers restored checking, the expected output, and the project test. All native successes checked stdout, stderr and status.
The standalone outputs were 1,475,688 and 1,492,280 bytes, respectively.
`run` includes the first launch of a newly linked binary; this is not a
steady-state throughput measurement. The baseline does not isolate compiler
phases or measure Linux latency, cold package downloads, or memory use.

### Hooked-list lender checker cost

On macOS arm64, a release CLI `check` of the imported
hooked-list lender (`tests/fixtures/borrowed_lease_lending/lending.vro`) took
37.1 s before and 20.8 s after changing layout combination to traverse paired
position maps and reuse borrowed rows (one run each, 34.2 s and 20.4 s user CPU).
A debug sample implicated position comparisons and layout normalization; the
check-only command does not invoke LLVM. This is a focused comparison, not a
workspace test timing or a bound on checker cost. A follow-up that bypassed
support-set construction for single-column choices did not help: two interleaved
release runs per variant took 21.1–21.7 s unchanged versus 22.4–24.0 s with the
change. It was discarded.

Disposable counters at `5de3d24` showed that the hooked-list fixture reached
26,500 normalization calls and 1,167,261 attempted layout combinations, with
586 successes and at most 70 simultaneous layouts. The empty-payload fixture
reached 1,700 calls, 158 attempts and 47 successes, with at most eight layouts.
These are the last reported checkpoints, not exact totals. In a second probe,
through the first 1.1 million attempts on the hooked-list fixture, the layout
keys always matched; 1,099,454 pairs failed the private-column check. Filtering
by layout key is therefore not a promising fix for this case. Investigate reuse
of failed pair decisions or a rejection index based on the observations, while
preserving ordered row factoring. Neither probe changed the checked contract.
An early rejection when changed rows on either side observe distinct leading
columns avoids scanning the rest of some incompatible pairs. Two interleaved
release runs per variant took 21.3–21.9 s before versus 20.3–20.8 s after on the
same fixture. This check leaves the full private-column test in place.
At `aa84f6e`, two follow-up probes did not improve the fixture: looking up only
changed positions when refreshing a small projection, and memoizing failed pairs
within a single normalization (invalidating entries for each merged layout).
Each used two interleaved release runs per variant; user CPU stayed near 19 s
in both the baseline and the variants. Neither change was kept. The memo probe
does not rule out avoiding repeated work across separate normalizations.
A further probe skipped trimming and pair scans when installing a uniformly
absent or constant row, which cannot change the layouts' observation support.
Two interleaved release runs per variant overlapped: 19.4–20.7 s before and
19.8 s after. The change was discarded. The remaining cost does not justify
another local shortcut without a profile identifying a larger source of work.

At `6fe1c3c` on macOS arm64, a five-second, 5 ms interval sample of release
checking still put `Position::cmp` at the top of the leaf stack counts, with
allocation/free also prominent. Two follow-up changes were measured separately
in three alternating pairs and discarded: short-circuiting private-column
support checks (lender median 19.6 s baseline vs. 20.0 s changed), and grouping
sorted layouts by exact binding keys to avoid comparing keys on every pair
(21.1 s baseline vs. 21.3 s changed). Seven paired CSV checks per probe showed
no material difference (116–128 ms medians). These do not support another local
factoring shortcut; they do not rule out a different representation or analysis.

At `bc90b82`, copy-on-write sharing of the current relation's three derived maps
(descriptor, role, and initialization projections) removed eager copies on
snapshots without changing the stored relation. In three alternating release
pairs the lender check's median moved from 19.67 s to 19.48 s. Seven paired checks
per ordinary application moved CSV report from 125 to 122 ms and log summary from
81 to 80 ms. All checks succeeded with empty stderr. The change was discarded:
the improvement was too small to justify the extra representation. The probe
left the frame's separate permissions, storage, and referent maps unchanged.

To reproduce the imported workload from the repository root, assemble the same
three-file fixture as the integration test. Checking `lending.vro` in place fails
because `source.vro` imports the example pool as a local fixture file.

```sh
cargo build --locked --release --bin vero
(
  fixture=$(mktemp -d)
  trap 'rm -rf "$fixture"' EXIT
  cp examples/resources/pool.vro tests/fixtures/borrowed_lease_lending/source.vro \
    tests/fixtures/borrowed_lease_lending/lending.vro "$fixture/"
  time target/release/vero check "$fixture/lending.vro"
)
```

Expect `checked 7 source file(s)` and empty compiler stderr.

### Small-program native build profile

On 2026-11-18 at `fbb6f20`, macOS arm64 / Apple M3 Max, Rust 1.100.0,
LLVM 23.1.5, and the debug CLI from `cargo build --locked --bin vero`, five
unwrapped fresh CLI processes per route gave the following medians (ms).
Native runs used the normal `-O2` path with no persistent build cache. The records
entry used `examples/records/input.txt`; both executable outputs were checked.

| Workload | Check | Build and run | Runtime rustc | LLVM version probes | Final clang |
| --- | ---: | ---: | ---: | ---: | ---: |
| `examples/records/main.vro` | 79 | 798 | 151 | 68 | 141 |
| `examples/basics/sort.vro` | 97 | 810 | 149 | 67 | 142 |

The last three columns are from a separate five-run series: forwarding wrappers
selected with `RUSTC` and `LLVM_BIN_DIR` timed the real subprocesses. Actual
MLIR lowering, translation, IR linking and optimization together accounted for
about 90 ms per workload in that series. Wrapper startup is excluded from child
timings; these columns do not partition the unwrapped CLI totals. Final clang
includes machine-code generation and linking, and frontend MLIR emission was not
isolated. No changes were made to code or cache state between invocations.

Runtime compilation is repeated and comparable in cost to final clang, but this
does not establish the net benefit of caching it. Compare cache misses and hits,
including toolchain validation and artifact access. This sample does not cover
edit invalidation, memory, or release-CLI latency.

### CSV runtime reuse probe

On 2026-11-24 local time, the release CLI at `129a3eb` ran the CSV report on
`sample.csv team` on macOS arm64 (Apple M3 Max, Rust 1.100.0, Homebrew LLVM
23.1.6). After warmup, seven rotated rounds compared the unwrapped CLI, a
forwarding `RUSTC` wrapper, and the same wrapper replaying previously compiled
runtime IR, archive, and native library requirements into each private build
stage. Every run checked exit status, empty stderr, and output counted
independently using Python's CSV reader. LLVM discovery, optimization and
linking were unchanged.

| Route | Median wall time (ms) | Range (ms) |
| --- | ---: | ---: |
| `vero check` | 455 | 249–520 |
| `vero run`, unwrapped | 2,732 | 2,374–4,041 |
| `vero run`, wrapper compiling runtime | 3,467 | 2,268–3,706 |
| `vero run`, wrapper reusing runtime | 2,349 | 1,841–4,251 |

The median paired saving was 703 ms, with one reversal; the wrapped Rust child
alone took a median of 730 ms. A workspace test run shared the host, so the
noisy absolute times are not an idle-host baseline. This was a fixed-input
reuse probe, not a cache: it did not measure compiler identity checks, cache
misses, artifact invalidation, or concurrent cache access. No reuse behavior
ships on this evidence.

### Reusing the runtime within `vero test`

On macOS arm64 (Apple M3 Max, Rust 1.100.0, Homebrew LLVM 23.1.6), a temporary
project declared four independent test modules, each returning zero. Release
CLIs at `67e016c` and with invocation-local reuse ran seven alternating pairs
after one warmup per binary. Each run checked exit status, all four `ok` lines,
and empty stderr. Median wall time fell from 3,668 ms (2,654–16,914) to 2,888 ms
(1,920–6,263), with a median paired saving of 920 ms. Host contention made the
absolute times noisy. The regression test counts runtime compilations separately
from this timing probe. The change does not cache anything between invocations
or avoid lowering and linking each target.

### Direct standard-stream writes

On macOS arm64 (Apple M3 Max, Rust 1.100.0, Homebrew LLVM 23.1.6), the native
CSV report grouped 10,000 distinct keys and wrote its report to a pipe. Both
executables used the normal native `-O2` pipeline. After one warmup per binary,
nine alternating pairs compared `8bfee27` with direct descriptor writes. Each
invocation checked exit status, exact stdout, and empty stderr. Execution only
(no build) took a median of 36.1 ms (34.6–40.7) before and 21.3 ms (20.3–24.0)
after; the median paired saving was 14.8 ms. This measures a write-heavy report,
not terminal rendering or every output workload.

`standalone_runtime_allocator_and_io_contracts` checks empty writes, closed
stdout, and broken stderr in isolated processes. The native writer fixture
checks exact stream routing and propagation of `IoError.Write`.

### Native optimization-level probes

On the same host and toolchain at `7b5584b`, temporary LLVM wrappers changed
only program optimization; embedded Rust runtime compilation stayed at `-O2`.
The debug CLI ran the records and sort workloads in fresh processes, with the
order rotated, one warmup per variant and workload, and seven measured runs.
All runs checked exit status, expected stdout and empty stderr. Median wall
times for `vero run` (ms):

| Workload | Both stages `-O2` | Both stages `-O1` | Both stages `-O0` |
| --- | ---: | ---: | ---: |
| Records | 801 | 784 | 734 |
| Sort | 795 | 791 | 733 |

A second wrapper replaced `opt -O2` with `opt -passes=verify` and left clang
at `-O2`. Over nine measured pairs per workload after warmup, alternating
order, the median paired saving was 21 ms for records (776 vs. 748 ms medians)
and 15 ms for sort (787 vs. 770 ms medians). Disabling clang's IR passes
instead did not consistently improve both workloads. Keep explicit LLVM
verification: this clang driver passes `-disable-llvm-verifier` by default for
IR input. These probes did not measure executable throughput, code size, or
debugging quality and did not change the shipped pipeline.

### Overlapping LLVM discovery with runtime compilation

On the same host and toolchain, compared the serial route at `c8884a3` with
LLVM version checks overlapping runtime compilation. One warmup per binary and
workload preceded nine fresh-process pairs with alternating order. Both builds
used the same inputs and native `-O2` path; every run checked exit status, stdout,
and empty stderr. Numbers are end-to-end milliseconds for `vero run`.

| CLI profile / workload | Serial median (range) | Overlapped median (range) | Median paired saving |
| --- | ---: | ---: | ---: |
| Debug / records | 809 (762–884) | 730 (715–856) | 57 |
| Debug / sort | 876 (828–965) | 787 (761–886) | 71 |
| Release / records | 748 (711–856) | 667 (646–834) | 59 |
| Release / sort | 756 (747–828) | 681 (671–759) | 75 |

This removes version checks from the serial path on these workloads, without
caching them or the runtime. It does not measure throughput of concurrent builds.
The native toolchain failure test also exercises simultaneous runtime and LLVM
failure, with the runtime diagnostic taking precedence and existing output preserved.

### Indirect-call result ABI cost

On 2026-11-14, macOS arm64 / Apple M3 Max, Rust 1.100.0 and LLVM 23.1.5,
three controls compared the direct-signature pointer ABI with the fixed-result
bridge ABI. Both compiler builds used the same worktree based on 91cce65 with
the lexical adaptation fix; the comparison changed native indirect entries,
not source behavior. Generated programs and runtime used the normal `-O2` route.
Each process performs 50 million calls through a pointer selected by its first
argument. After one warmup per binary/mode, six fresh-process trials alternated
before/after order:

| Source control | `long-mode` median ms, before / after | `x` median ms, before / after |
|---|---|---|
| u64 xorshift (`tests/fixtures/native/function_pointer_u64_loop.vro`) | 77.385 / 77.432 | 77.207 / 77.386 |
| f64 addition (`tests/fixtures/native/function_pointer_f64_loop.vro`) | 40.083 / 39.969 | 39.785 / 39.817 |
| f32 addition (`tests/fixtures/native/function_pointer_f32_loop.vro`) | 40.486 / 40.046 | 39.890 / 39.946 |

Independent Rust u64 loops confirmed outputs `11169318891634161112` for
`long-mode` and `11914616370922984574` for `x`. Floating controls assert the
expected exact accumulation or f32 saturation, then print `0`. Each output has
LF and status zero. All six executables occupied 1,474,184 bytes. These runs
detected no regression in these controls, not a general callback-cost bound.
An all-memory-result draft took 123.5–124.2 ms for u64 `long-mode`; routing all
scalars through integer bits instead took 164.4 ms median for f64 versus 40.2 ms
before. Separate integer/pointer and floating register lanes avoid both round
trips while keeping one result convention. Bridges may still add code, calls or
other costs; aggregate and broader application costs remain unmeasured. There
are no timing assertions in tests.

Build each source with `vero build SOURCE -o OUTPUT`, then run
`OUTPUT long-mode` and `OUTPUT x`. Source checking and native build timing were
not measured by this comparison. This is not records-workload qualification or
an advance of the platform checkpoints below.

## V1 qualification boundary

The coverage catalog identifies source and tests for the V1 subset. Its bounded
model can expose counterexamples in the modeled transitions. Native claims are
tied to the committed source and routes under [platform evidence](#platform-evidence).
For Clean-Slate, use the [language specification](spec/README.md) and the
[implementation and qualification roadmap](roadmap.md#clean-slate-vero-implementation-and-qualification).

### Bounded ownership model

`tests/core_model.rs` runs a test-only transition model in
`tests/core_model/state.rs`, with borrow/capability rules in
`tests/core_model/borrowing.rs`, the loan graph in `tests/core_model/loans.rs`, and
slot scenarios in `tests/core_model/slots.rs`. It parses no source and changes no
production compiler behavior. Run it independently with `cargo test --locked --test core_model`.

Fixtures supply resolved storage identities, owned-record paths, Copy facts, declared
capability envelopes, and the calls/regions crossed by a checked control edge.
Separate continuing states retain initialization/loan correlations. The model covers
exact subtree repair, partial cleanup, shared descriptor copies, parent/child lineage,
retained dependencies versus usable caller authority, frozen reservations, all-or-nothing
activation, selective cancellation before cleanup, retained prepared owners, held
results against conservative generic/custom Drop, one readiness predicate across
modeled owned acquisition entry points, and the distinction between disposal
and an ordinary transfer into surviving storage. Disposing a borrowing carrier
runs its hook and leaves the pool slot empty. In a separate scenario an ordinary
consuming call acquires the descriptor and stores it into a continuing slot, so
the backing remains borrowed until that slot is destroyed. These are abstract
states, not a proof of typed Option replacement. Slot scenarios
distinguish a lent child's retained storage dependency, a copied shared descriptor's
existing data dependencies, and initialized exchange returning the displaced descriptor.
They also exercise nested lending/copying, shared-access clamps, disjoint data borrows
through one frozen slot, and prospective nested-capability checks before call activation.
Modeled owned acquisition rejects both missing storage and suspended capabilities
before transfer. Initialized exchange checks incoming and displaced readiness through
the real slot route; it cannot transport a suspended parent. Direct overwrite remains
distinct because plain descriptor cleanup does not dereference its referent.
The displaced-child publication scenario additionally keeps both receiver fields
initialized, rejects reinstalling the suspended displaced descriptor before any
replacement cleanup, and installs its child instead. Destroying the plain displaced
carrier before or after that installation preserves the child's old backing loan
while a fresh receiver can use the current replacement and child. Cleanup of that
current record finally releases both actual backings. This uses resolved, fixed
record/descriptor shapes, not typed Option transitions or source-origin inference.
This remains bounded evidence, not application of that predicate to every source acquisition
form or a replacement for compiler checking.

The model enumerates the bounded orderings of a shared read and activation, not
arbitrary programs or a general loop fixed point. This evidence excludes
source/type/origin/liveness inference, uniform ready acquisition across all source
forms, complete shared data readability, refinement invalidation by arbitrary mutable
bodies, collections/variants, and the operational raw-memory/ABI model. Cleanup
models the declared capability boundary and
ordering, not execution of arbitrary hooks. Fixtures cannot establish a new source
capability, qualify a design witness's native route, or prove language soundness.
The production compiler is partially migrated; base consuming/reference matching
is implemented, including root bool/integer literal and inclusive-range arms,
writable leaves, whole-binding catchalls after literal or constructor arms,
irrefutable fixed-integer range declarations/record leaves, and conjunctive
bool/integer tests through root records and recursively nested single-payload
constructors, including irrefutable constructor declarations and joint-irrefutable
recursive alternatives with persistent selected declaration cleanup order, and
borrowed-binding guards with checked retry histories, early-exit declarations, and
contextual enum case patterns and constructor expressions.
Modular call permissions and later
combined lending qualification remain unfinished.
Historical platform checkpoints below are unchanged.

### Compact owned-product DAG check cost

On 2026-11-10, macOS arm64 with Rust 1.99.1 release compilers, three interleaved
fresh-process `check` trials compared baseline 5359314, f0cb09e and fc1df7d after
untimed warmups. Inputs define `D0 {}`, then `Di { left: Dprevious, right:
Dprevious }`, an unused owning `DN` parameter returning Unit (the then-current spelling), and main returning
zero. There are no field operations, hooks or native emission. Every measured
check succeeded with identical output and no stderr; each had a 10-second process
cap, which none reached.

| Depth / source bytes | Baseline 5359314 | Eager f0cb09e | Sparse fc1df7d |
|---|---:|---:|---:|
| 8 / 284 | 4.43–4.74 ms | 104.46–106.49 ms | 4.50–5.12 ms |
| 10 / 342 | 4.74–5.33 ms | 1.894–1.908 s | 4.60–5.42 ms |

Sparse-only depth-12 and depth-16 checks also succeeded (404 and 528 source bytes;
one sample each, 4.71 and 4.53 ms). These observations include process startup;
they establish correction of this compact-DAG regression, not a general compiler
complexity bound, native-performance result or whole-suite speedup. The structural
regression checks below avoid wall-time assertions.

At a647581 on the same host/toolchain, tuple-product CLI inputs defined `D0 {}`,
then `Di { pair: (Dprevious, Dprevious) }`. An unused owning DN function selects
`value.pair.0.pair.0` and `value.pair.1`; main forms that function's pointer without
calling it. With one LF after each declaration, depth 12/16 inputs were 443/555
bytes. Seven fresh-process release `check` trials after one untimed warmup per
input measured 5.12–5.38 ms and 5.16–5.43 ms respectively, including process startup.
No task-owned test gates were running during these samples. These are bounded
shared-type-DAG checks, not a general complexity guarantee. The committed
`compact_tuple_products_preserve_shared_type_dags_without_eager_presence_expansion`
test in tests/semantics/tuples.rs checks depths 8/12/16, with native compilation
of the unused function-pointer case at depth 12 and no timing assertions.

## Coverage and evidence navigation

| Contract or risk | Current evidence owner | Distinct protection |
|---|---|---|
| Syntax/formatting | src/lexer.rs, src/parser.rs; tests/semantics/checking.rs, tests/semantics/format.rs, tests/semantics/branching.rs, tests/semantics/nested_references.rs | `@derive(Copy)` and `@must_use` visibility and spans, multiline attribute comments and round trips, retired bracket syntax, distinct unsupported/unknown derive entries, malformed/duplicate/misplaced attributes rejected in checking and formatting, nested reference spans, word-led Boolean precedence and rejected symbolic Boolean infixes, `deref` precedence and formatting, rejected prefix `*` with unchanged infix multiplication, unchanged temporary/access restrictions, multiline headers, tails/semicolons, else-if, patterns, record-initializer shorthand/spans, comments, idempotence, CLI replacement |
| Directory formatting | tests/semantics/format.rs | CLI checks nested `.test.vro` sources in path order, skips discovered file and directory symlinks, and rewrites valid files without replacing a malformed file. |
| Infix line continuation | src/parser.rs, src/format.rs; `integer_bits_and_comparisons_execute_with_fixed_width_and_checked_counts` in tests/native.rs | An incomplete binary operand can cross newlines and comments without changing precedence or joining the next statement. Formatting round-trips the continued expression; native `and`/`or` still skip trapping operands. |
| Accepted-core transition model | tests/core_model.rs; tests/core_model/ | Bounded ownership/loan/slot/call/cleanup relationships, non-publishing disposal, and loan retention after an ordinary consuming store; no production source or native qualification |
| Diagnostic context | src/source.rs; tests/semantics/diagnostics.rs; tests/semantics/checking.rs; tests/semantics/entry.rs | Bounded/tab-aware Unicode excerpts, byte-based labels, causal move/loan origins across branches, generic Copy-proof versus known-affine pattern explanations, implicit pattern-completion Drop conflicts, one warning per source expression/pattern through loop and alternative replay, public-type irrefutable declaration-else coverage rather than known values or generic specialization, unchanged native cleanup with exact warning forwarding (tests/semantics/early_declarations.rs), strict runtime stderr; twenty nested ordinary/alternative matches reject T010 on ordinary Rust test-thread stacks after a historical 2 MiB embedding-thread abort; no structured/JSON output or fix-its |
| Live-loan use notes | tests/semantics/diagnostics.rs; src/check/flow/live.rs | B002 points to a use of the overlapping descriptor rather than a sibling field and can identify a use reached on a loop backedge. The note is not required for conflicts retained only through cleanup or indirect authority. |
| Variant-like catchalls | tests/semantics/diagnostics.rs | A final `Green` binding warns even when `Color.Green` is not visible as a bare name. The binding still covers `Blue`; an explicit `.Green` alone is nonexhaustive. Borrowed `Option` matching warns once through loop replay. |
| Parameterized inherent impls | tests/semantics/generic_impls.rs; src/check/methods.rs; src/check/headers.rs | Type/origin binders, inline/where Copy/Sized/outlives bounds, target-formation facts inherited by associated members, and independent member binders. Native dot/qualified/unbound-pointer calls copy scalars while an unbounded affine container transfers Token 42 with exactly-once cleanup. Checker-only cases protect phantom/erased-target requirements, structural type/origin closure before pointer validation, malformed pointer-output diagnostics, missing public proof, nested pointer-domain isolation, cross-impl fact isolation, nominal affinity, unsized arguments, and stronger Drop bounds; formatting roundtrips preserve the bounds |
| Generic Drop | tests/semantics/generic_drop_headers.rs; tests/semantics/generic_drop.rs; src/check/drop.rs | Nominal-only resolved alias requirements, complete kind-correct binder coverage, structural/mixed bounds, per-instantiation hook mapping and permutations; Drop-bearing Exclusive member envelopes, Element/coarse hidden effects, and ungrounded publication remain restricted |
| Lexical `Self` | tests/semantics/generic_impls.rs; [explicit-release pool](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/resources/explicit_pool.vro) | Native method signatures, local annotations, record literals/patterns, qualified calls, enum cases and a custom Drop receiver use the exact implementation type. Permuted origin/type binders and an independent member binder preserve the real affine payload and its cleanup. Checker controls reject reapplying or changing `Self` and using it outside an implementation. |
| Native instance/layout closure | src/ir/instances/; src/backend/mlir/layout.rs; tests/semantics/generic_drop.rs | Entry-only roots, shared cleanup/layout closure, finite cleanup cycles/permutations/resets, selected growth versus implementation budgets, nominal substitution preflight and deep declaration-order-independent layouts |
| Origin spelling | src/parser.rs, src/ir/type_names.rs tests; tests/semantics/origin_elision.rs; examples/records/parser/index/index.vro | Marked generic arguments, independent type and origin namespaces, bare reference origins, outlives bounds, invocation domains, formatter stability and retired syntax rejection. The records lookup preserves its declared output relation through helper extraction. Loop labels still use apostrophes. |
| Scalar spellings | tests/semantics/{checking,integers,floats,entry}.rs; examples/byte-map/map.vro | Lowercase primitive names in type and qualifier positions, source-facing diagnostics, name reservation, and no builtin uppercase aliases. Existing native numeric and entry tests exercise unchanged widths, conversions, layouts, and exit status. |
| Types/access/inference | tests/semantics/checking.rs, tests/semantics/inference.rs, tests/native.rs | Privacy, one binding type, component/numeric constraints, conflicts/holes, initialization, shadowing, escape, structural flow, must-use independent of affinity; current checking implements the accepted shallow rule and the general unused-value warning |
| Owned record-field transfers | tests/semantics/field_transfers.rs; tests/fixtures/field_transfers/; tests/semantics/{checking,diagnostics,patterns}.rs | Native unknown-A/B extraction, immutable local/parameter transfer, affine borrowed rows and exclusive Slice fields through imported named helpers, concrete affine Drop function-pointer results, correlated field presence/DATA and outgoing values across remaining sibling hooks, explicit release of a lease from a partially moved record with recheckout and retained-backing rejection, disjoint field moves during nested indexed-address capture with overlapping mutation rejected at its span, both conditional cleanup paths, repaired backedges, nested/subtree/root replacement, temporary remainder regions, interrupted return/error/break repair, consumed record payloads, and distinct zero-sized Drop flags. Checker-only intended B001/B004/B002/B003 cases protect incomplete whole use, missing ancestors, repeated extraction, immutable repair, custom-Drop ancestors, borrowed/indexed holes, actual slot leases, remaining cleanup loans, temporary escape and jointly unusable immediate projections. Copy proofs preserve fields; concrete Copy specialization does not rescue an unbounded generic move. This does not qualify tuples, arrays, Box, closures, or the pre-existing opaque-family/repeated-port callable gaps. |
| No-data declarations | tests/semantics/void.rs; tests/fixtures/void/; src/parser.rs; src/format.rs | Fixed omitted results before body/caller checking; one void/empty-tuple identity in generic pointers, references, Results and zero-sized Lists; ordinary unary versus nullary arity; imported functions/methods, owning generic cleanup, Drop and interrupted argument preparation. Annotation-preserving formatting, no builtin Unit alias, and checker-only body/result/arity/never conflicts. General trait signature inheritance remains design-only. |\n| Structural tuples | tests/semantics/tuples.rs; tests/fixtures/tuples/; src/parser.rs; src/ir/type_names/tests.rs; src/backend/mlir/layout.rs | Structural identity, void/grouping/singleton reification and formatting, decimal selectors and checked ordinal bounds, local inference without projection-arity guessing, interface Sized/Copy/privacy and inhabitation. Native named/indirect independent exclusive Slice results, imported affine borrowed-row packing/extraction, generic closed affine pointer inputs, callee snapshots, selected pattern residue/guards, actual descriptor-slot leases, temporary cleanup, conditional holes/repair, ZST flags and tuple List-element drop callbacks. Generic shared Slice projection of a tuple element preserves a fat shared descriptor beyond the tuple-list metadata and Token cleanup. Both tags of an imported nested tuple/Result route return the actual lease. Explicit release after tuple extraction and on the refusal path permits recheckout while retaining the backing loans. Negatives check only and assert ownership/lifetime/grammar reasons, including joint literal readiness before immediate projection and RHS readiness after destination effects. Bare unused tuple/record products warn W001 and clean sibling hooks in order; nested products, block results, selected temporary residue and explicit discard retain their distinct cleanup timing. The recursive authority unit in src/check/authority.rs inspects empty DATA/conditional-DATA/derived publication for both tuple result ports across ghost, named-recursive, raw factory and wrapper calls, without treating normal-return V/E as established G. This does not qualify split, arrays, closures, general opaque/repeated callable ports, or native32. |
| Sparse owned-product cost and correlation | src/check/body/ownership.rs tests; src/check/body/capabilities/current/tests.rs; src/backend/mlir/tests.rs; tests/semantics/field_transfers.rs | A compact depth-8 binary nominal DAG starts with one source presence fact; field operations and cleanup retain only selected overrides. Late descendant materialization and missing-field schema joins preserve presence/DATA correlation and do not confuse a partial parent's presence with whole readiness. Cleanup-free native ownership metadata is constant. Depth-4/8/12 source checks and a selected depth-12 affine function with field moves preserve successful checking/native execution without timing assertions. No general compiler-cost bound is claimed for arbitrary cleanup effects or type families. |
| Temporary ownership identity | tests/semantics/temporary_identity.rs; tests/fixtures/tuples/identity.vro | Redundant move of a fresh exclusively borrowing owner reproduced B002 before the fix. Native ordinary/nested move, block/if/match/loop results, coercion, field selection and residue, replacement, generic consumption and resource forwarding destroy each owner once on both branch paths. Completion and finite effects use recorded ownership rather than diagnostic spans; loop jump targets survive rewritten expression spans. Ghost publication checks keep established G separate from normal-return V/E. |
| Consuming prelude `drop` | tests/semantics/drop.rs | Native generic disposal and disposal of a fresh owner run the actual hook exactly once before reusing its exclusive backing. Checker controls cover shadowing, owner reuse after transfer, and rejected receiver, qualified, and function-value access to a `Drop` hook. Does not qualify non-publishing destruction. |
| Function/intrinsic preparation | tests/semantics/reservations.rs; tests/semantics/checking.rs; tests/semantics/records.rs | Direct/adjusted exclusive addresses versus actual descriptors, scalar reads before activation, parent rebinding, slot guards, nested-call conflicts, selective loop/return cancellation, acquired-prefix cleanup, builtin mutable receivers, same-List Copy reads; initialized exchange uses the same lifecycle |
| Explicit-slot pipes | tests/semantics/pipes.rs; cleanup fixture (`tests/fixtures/pipe_cleanup.vro`); [records listing](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/records/list/main.vro) | Input preparation precedes a computed callee and all written operands; named slots, defaults, chains, indexed places, exchange, variant construction, `catch` and `map_err` preserve ordinary typing, ownership and execution. Exact cleanup distinguishes interruption on either side of the slot, recovery during preparation and failure after delivery. Checker-only B001/B002 cover a previously moved input, a held shared loan, a reserved address, conflicting activation and returned backing. |
| Function pointers | tests/semantics/{function_values,borrowing_function_values}.rs; src/check/{callable,invocation}.rs unit tests; src/ir/function_pointers.rs; src/backend/mlir/tests.rs; tests/semantics/entry.rs and examples/basics/{callbacks,borrowed_callbacks}.vro | Structural Copy addresses, once-selected generic types, nominal/type-hole inference and independent nested frames; fresh reference and borrowed-record inputs, fixed data origins, conditional Copy domains isolated from enclosing promises, public adaptation under checked declaration facts, and preserved result correlations. Publicly uninhabited outputs adapt without equating result types; inferred/explicit/stored pointers, source-hole context, nested variance, reverse/private-body/storage-invariance negatives, scalar-bit return classes and fixed-result native entries are covered. Native `never` targets preserve their input through an eight-i64 destination and trap; an indirect generic `(T, never)` result reaches its target and traps without materializing T. A returning generic enum with a publicly impossible payload transfers and destroys the live affine arm; making the generic arm inhabitable still rejects; adapted returning affine tuples preserve payloads, callback execution and exactly-once Drop. x86-64 emission checks the result-independent entry shape, not native execution. Native indirect calls freeze the callee before arguments, retain shared/exclusive results and data beyond temporary Row storage, forward generic read-only results, consume opaque borrowed owners with exactly-once Drop, cancel interrupted preparation, and reuse one comparator across backing-data scopes. The recursive-contract fixture covers unused self formation, independent literal factories, generic callback-slot replacement, same-contract recursive siblings across builder calls, frozen callee selection despite self-replacement, and code-only recursive records. Scoped WF units cover erased alias arguments, completed nominal/input facts, output goals and compositional Copy. Precise T010 gaps remain owned opaque producers/family-to-descriptor adaptation, writable opaque families, repeated outputs/writable ports and dependent nested binders; this is not full callable/closure or general lending qualification. |
| Acquisition/assignment | tests/semantics/acquisition.rs, tests/semantics/readiness.rs, tests/semantics/owned_headers.rs, tests/semantics/assignment.rs, tests/semantics/exclusive_drop.rs; src/ir/instances/tests.rs | Explicit Copy moves invalidate scalars, shared descriptors and function pointers across bindings, calls, fields, matches, branches and loop backedges; borrowed/indexed/custom-Drop extraction and live-loan conflicts reject at their operations. Native Copy field repair, generic descriptor transfer, fresh-result evaluation once, argument snapshots and surviving sibling Drop; specialization preserves forced Move with `T:Copy`, including abandoned prefixes. Managed claims/unique backing are not qualified. Owning headers, independent local writability, owned descriptor slots, acquisition with ordinary reference values, bounded shared-input borrowing and separate dot adjustment, descriptor transfer/reborrow, B001 on implicit field reads/writes through moved descriptors, readonly clamps, uniform ready acquisition and reference formation, completed-value joint usability before immediate projection, rejected suspended local/constructor/pattern/result/discard/exchange transport, RHS-first evaluation and post-destination installation readiness, held operands, skipped targets, cleanup; native long detachment, implicit plain-parent cleanup and abandoned-call cancellation; native generic record shorthand preserves Copy/transfer, borrowing, field order and custom Drop; non-generic Drop field publication preserves the backing loan |
| Primitive compound assignment | native fixture (`tests/fixtures/assignment/compound.vro`); tests/semantics/assignment.rs; examples/log-summary | Place and index effects run once before the RHS, rebinding an independent slot does not retarget the update, and RHS propagation cancels before crossed Drop hooks. Tests cover primitive arithmetic and shifts, traps, overlapping writes and live loans, and exact destination types. No trait dispatch. |
| Bounded shared-input borrowing | tests/semantics/{acquisition,assignment,contextual_constructors,integer_patterns}.rs; shared-assignment fixture (`tests/fixtures/assignment/native_shared_assignment_freezes_the_rhs_target_before_destination_effects.vro`) | Checker coverage spans direct, qualified, intrinsic and function-pointer inputs, fields/payloads, typed initializers, results and assignment RHSs; joint unknown-target inference in both orders; explicit/expected reference contexts including later annotations; nested operand inference that must not manufacture a borrow request; ordinary generic identity and owning-scalar rejection. Native execution covers affine indexed storage, temporary/forced-move cleanup, once-only producers, shared-descriptor snapshots before later argument effects, explicit exclusive-source weakening at multiple depths and rigid generic plans specialized with reference types. Shared assignment executes the RHS before destination effects, preserving its original target across independent parent-descriptor rebinding; the parent remains usable afterward. Assignment negatives identify conflicting destination mutation at its call span, temporary-backing escape and explicit-move source reuse. Checker-only negatives retain moved/borrowed Copy restrictions, suspended parents, shared clamps, actual backing loans, source writability/conflicts and temporary escape. Pending constructors do not establish returnability; numeric loop/match contexts preserve declared widths. Component demand remains field-precise across receiving routes, so unrelated sibling loans can end. Managed-storage protocols and general operator transparency are not qualified. |
| Methods/origins/applications | tests/semantics/methods.rs, tests/semantics/origin_methods.rs, tests/semantics/checking.rs; src/check/inference.rs | Module ownership, member collisions/privacy, separate binders, B001 on moved dot-receiver descriptors, current invariance, phantom bounds, all actual suppliers/original slots; deferred-demand checks freeze supplied validity before later source metadata changes, retain every real subsequent supply, and reject missing declared bounds; static/absent alternatives preserve stronger actual validity, while entirely absent payloads, real nonstatic suppliers and unknown private-producer payloads cannot acquire static validity by vacuity |
| Origin elision | tests/semantics/origin_elision.rs; src/check/headers/{elision.rs,tests.rs} | Native imported origin-only aliases/records, implicit versus explicit call slots, receiver/free/generic forwarding, Result-wrapped references/views, receiver-bound carried defaults, independent shared data and writable reborrows; static labels and publicly static-equivalent inputs do not compete with nonstatic candidates; frozen header checks cover declared/transitive/input-WF static proofs, changed static-reference defaults, static-only fallback and preserved named binders; output proof recognizes static as an intermediate outlives node; ambiguous competing sources, absent/erased candidates, output-bound laundering, invariant nesting and local value/descriptor-slot escapes reject before emission |
| Infallible extraction | tests/semantics/infallible_extraction.rs; tests/semantics/checking.rs; tests/native.rs | Native plain T/void extraction using a public empty error with private uninhabited fields, actual affine generic payload transfer and exactly-once Drop, u8 success context, and temporary-owner cleanup after the surrounding consuming call; public generic emptiness, later local error constraints and separate success/error inference, including nonforcing contexts on impossible operands/branches, qualify without whole-Result conversion; possibly inhabited/unknown generic errors, private known-Ok producers, invented empty errors, implicit conversion, mismatched propagation errors, shared affine extraction and local-loan escapes reject |
| Standard Option propagation | tests/semantics/option_propagation.rs; native fixture (`tests/fixtures/option_propagation.vro`); examples/records/lookup | Inference and standard identity through aliases, same-carrier absence with a different payload type, no implicit Option-to-Result conversion or borrowed affine extraction. Native generic affine payload transfer, retained temporary backing through an immediate call on Some, and ordered cleanup of the temporary and prepared owner before the None return. The records CLI forwards absence in its borrowed projection helper and maps it to the existing missing-key status. |
| Catch operand regions | tests/semantics/result_recovery.rs | Native success retains support through an immediate consumer; failure cleans it before reading the counter in recovery. Continuing scalar and borrowed recovery clean exactly once on both paths. The borrowed result selects a different backing in recovery; immediate calls and direct dereference check, while escaping the expression and accessing the live counter still reject. |
| Lexical Result recovery | tests/semantics/result_recovery.rs; tests/fixtures/result_recovery/{ownership,control}.vro | Native actual generic affine success/error forwarding, record/constructor error patterns, selected-only outer-owner acquisition, ignored-error and head cleanup before continuation, retained success ownership, guard release, prepared outer owners/reservations, operand return/propagation, handler propagation and enclosing loop exits; left-associated/grouped recovery and formatter round trips. Checker coverage includes public emptiness, ordinary success inference, impossible-handler checking, unknown-component/selective-pattern/custom-Drop/shared-affine/view-retention negatives, and incremental T010 rejection of long catch chains. Current syntax only: prefix try, pipes, reference-binding leaves and complete design specimens are not qualified by these fixtures. |
| Checked indexing | tests/semantics/indexing.rs; tests/fixtures/collections/checked_indexing.vro | Native List/Slice Copy reads, shared/exclusive generic element helpers, affine borrowed rows and stored references, current slice-slot retargeting (including owned fields) and old children, repeated loop targets, direct growth versus preformed views, nested slot stability, RHS/base/index effects, indexed-callee snapshots before argument mutation, initialized replacement and exact cleanup, return/break abandonment, moved/reinitialized bases, ZST counts, negative/high/empty (including never-element) bounds before addresses with no unwind; intended-span readonly, affine extraction, dynamic exclusive-pair, temporary escape, backing mutation and continuing reference-storage lease negatives; checker component demand through static/nested-field retargets, whole-value continuations minus overwritten fields, RHS reads, branch/loop/guard retries, sibling and alias retention, observing cleanup, and non-killing coarse Element writes; neutral bracket classification and formatter round trips. No Array, optional lookup, generic slicing/splitting or byte-alias qualification. |
| Call-only implicit exclusive reborrowing | tests/semantics/reservations.rs | Native direct and indirect calls, named arguments, generic `mut T`, tuple and record descriptor places, List/Slice projection, initialized exchange, returned children and early propagation. The captured address survives later descriptor rebinding, temporary shared reads end before activation, and a returned child keeps its parent suspended. An unfixed generic `T`, an initializer and an explicit `move` retain ordinary transfer behavior. No erased-object or pipe qualification. |
| Reachable call-reservation conflicts | tests/semantics/reservations.rs | Checker-only controls reject a surviving shared borrow of a descriptor slot that exposes the reserved target, directly or inside an owned record, and in either argument order. Native controls allow a temporary scalar read through that slot and a live argument reaching distinct storage. |
| Named source calls | tests/semantics/reservations.rs; examples/records/parser/index/index.vro | Reordered owners prepare in written order and clean up in parameter order. Abandoned calls clean acquired prefixes without invocation. Dot receivers and explicit named exclusive operands retain reservation behavior. |
| Exclusive product preparation | tests/semantics/reservations.rs | Native record/tuple literals let later initializers read the reserved target, retain the original address across descriptor reassignment, and cancel before ordered prefix and guard cleanup. Negatives reject protected writes and overlapping reservations and keep nested/block borrows active. |
| Interrupted record and call preparation | fixture (`tests/fixtures/reservations/record_preparation.vro`); tests/semantics/reservations.rs | Native `?` preserves the actual error and cleans prepared fields or arguments in reverse order. Interrupted direct/indirect calls never enter the record-producing function; successful routes run the completed record hook and field cleanup. Checker rejects a later write conflicting with a prepared field loan. Does not qualify construction reservations or positional record constructors and their function values. |
| Imported row-step refusal and continuation | row-step fixture (`tests/fixtures/result_recovery/row_step/main.vro`); tests/semantics/result_recovery.rs | A single imported generic step invokes the policy and packages its result with the carried owners preserves prefix, refused owner and deferred tail for abandonment or repair; native cleanup order and checker-only use-after-move control. A runtime-selected callback (`tests/fixtures/result_recovery/row_step/borrowed_callback.vro`) returns an affine row with an exclusive loan in either result arm. The accepted prefix and deferred tail already own exclusive loans when the policy runs. All three loans are usable together in each returned arm; direct backing writes reject before and after packaging, and become usable after the match. A second runtime-selected callback control (`tests/fixtures/result_recovery/row_step/callback_replacement.vro`) shows that the same concrete pointer type admits either returning the original owner or destroying it and returning a newly constructed owner with a static label; generic recovery preserves the actual outcome and exact cleanup order. Not a generic fold loop, lending iterator or stateful closure. |
| Owned cursor fold and resumption | owned-loop fixture (`tests/fixtures/result_recovery/row_step/owned_loop_main.vro`); tests/semantics/result_recovery.rs | Imported generic cursor and List state, runtime-selected count policy, exact refusal, repair, continuation without replay, and Drop trace. Exclusive loans in the accepted prefix, refused item and remainder stay live; using the item after retry moves it rejects. No allocator refusal or trait-based fold. |
| Named generic refusal callback | tests/semantics/result_recovery.rs | A named generic `T -> Result[void, Refused[T]]` item forms a concrete function pointer. The refusal carries a checked reason alongside the row. The row retains its actual exclusive loan through field extraction and drops once; direct writes to its backing value while held reject. |
| Generic dispatch with a fixed callback input | tests/semantics/function_values.rs | `dispatch(callback, row)` infers the owned row type and its fixed origin from the callback. Native execution confirms the callback consumes the row and its destructor updates the borrowed counter once. |
| Named generic row callbacks | borrowed callback fixture (`tests/fixtures/result_recovery/row_step/borrowed_callback.vro`); tests/semantics/result_recovery.rs | Runtime selection between generic success and refusal items adapted to one concrete pointer type. The expected pointer fixes the item type and its enclosing origin without written type arguments. The returned row retains the original exclusive loan through generic packaging; mutation through the row succeeds, direct mutation while held rejects, and the native Drop trace is unchanged. |
| Indirect replacement of an owned row | callback replacement fixture (`tests/fixtures/result_recovery/row_step/callback_replacement.vro`); tests/semantics/result_recovery.rs | One concrete pointer type can forward a row or destroy it and return a new row borrowing a separate argument. Native execution checks the selected label and exact Drop order. Either backing buffer may still be borrowed until the result ends. |
| Imported generic retry policy | generic retry fixture (`tests/fixtures/result_recovery/row_step/generic_retry_main.vro`); tests/semantics/result_recovery.rs | Native whole-owner policy invocation, success and retry, replacement from a differently typed input, exact Drop order, and fresh factory output. Rejects source reuse and conflicting writes while either possible result loan is live. |
| Generic owned success and refusal | generic outcome fixture (`tests/fixtures/result_recovery/row_step/generic_outcome_main.vro`); tests/semantics/result_recovery.rs | Runtime-selected imported policy, exclusive loans and exact Drop order in both arms, retry and abandonment. Either arm conservatively retains both eligible input loans. A generic wrapper adds refusal metadata without releasing the payload’s loan; tag changes and extra effects are rejected in this route. |
| Indirect selection between owned loans | callback supplier fixture (`tests/fixtures/result_recovery/row_step/callback_supplier.vro`); tests/semantics/result_recovery.rs | Two named generic items with distinct formal input types adapt to one concrete pointer type, which can return either affine input. Native execution mutates the selected backing value and drops the unselected owner first; checker-only writes reject against either backing place while the result is live. |
| bool success with a fresh generic error | `policy_relay_can_propagate_error_and_rewrap_bool` in tests/semantics/result_recovery.rs | Direct forwarding and immediate `?`/`Ok` rewrap of `Result[bool,E]` share one native fixture. Success preserves false; both refusal paths return the actual Drop-bearing error, destroyed once per call. Fresh comparator invocation origins and loop propagation remain outside this route |
| Fixed-origin shared comparator relay | `shared_comparator_relay_retains_the_error_backing` in tests/semantics/result_recovery.rs | Native forwarding of two shared reference operands with distinct fixed origins through a bool rewrap or explicit discard into `Result[void,E]` preserves the borrowed generic error. Checker negatives verify that neither route permits mutation of its backing while the error survives |
| Fixed-data callback through generic slice access | `fixed_data_result_does_not_borrow_local_slice_storage` in tests/semantics/result_recovery.rs | Native shared key survives an exchange of its containing rows and disposal of the list; mutation of the actual key backing while the result survives rejects. This is not generic comparator-error or sort qualification |
| Bounded stable mutable sort | [sort example](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/basics/sort.vro); tests/semantics/entry.rs | Imported generic element exchange through `Slice.swap`, concrete-error pointer comparator, retained permutation on refusal, stable retry and exact Drop trace; no arbitrary generic error or stateful closure claim |
| Exclusive List-to-Slice inputs | tests/semantics/reservations.rs; examples/basics/sort.vro | Native direct and indirect calls exercise reservation, later shared reads, descriptor retargeting, cancellation, and transfer. Checker negatives distinguish already-active loans, protected writes, moved descriptors and attempted slot or readonly projection. |
| Reference-typed locals | native fixture (`tests/fixtures/assignment/borrowed_locals.vro`); tests/semantics/assignment.rs; [log summary](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/log-summary/app/main.vro) and [CSV report](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/csv-report/app/main.vro) | Explicit target and descriptor-slot borrows, forwarding computed descriptors, shared descriptor copies, one-time indexed address evaluation, and explicit List views. Checker negatives cover value transfer, temporary escape, shared clamping, slot writability, and absence of implicit borrowing through annotations and control-flow results. |
| Reference-typed parameters | native fixture (`tests/fixtures/borrowed_parameters.vro`); tests/semantics/borrowed_parameters.rs; tests/semantics/traits.rs; src/parser.rs | Function, method and trait headers bind descriptors with the reference type after the colon. Parser/checker and formatter reject legacy prefixes, including origin-annotated forms. Canonical origin-annotated and writable-slot headers round-trip. Native direct, named, method and indirect calls cover explicit scalar dereference, indexed Slice access, generic lending and descriptor transfer, initialized exchange through an actual descriptor-slot borrow, and RHS effects before replacement Drop and final disposal. Checker negatives distinguish referent access from slot writability and retain shared clamps, affine extraction restrictions, suspended-parent conflicts and temporary-loan escape checks. |
| Shared List-to-Slice inputs | tests/semantics/shared_search.rs; examples/basics/search.vro | Imported generic search and function pointers accept lists and shared list references at known shared slice inputs. Tests cover joint element typing, temporary and retained backing loans, and conflicting mutation during later argument evaluation. |
| Generic shared search | tests/semantics/shared_search.rs; examples/basics/search_algorithm.vro; tests/fixtures/shared_search | Native lower-bound search through an extracted helper and imported module, int and affine borrowed-row callers, duplicate/empty/past-end cases, unsized keys and exactly-once row cleanup. Returned row references survive temporary query configuration and do not retain a mutable query key; sequence-owner and stored-key mutation reject at the mutation while a result lives, then pass after its last use. This qualifies the named function-pointer route, not traits, closures, sorting or lazy lending adapters. |
| Generic argument mapping | tests/semantics/generic_arguments.rs; tests/fixtures/generic_arguments; src/parser.rs tests | Native imported mixed-origin/type records, aliases and enums; interleaved binders, independent owner/member vectors, nested type origins, full/abbreviated equivalence, absent/empty/partial local applications and named function-value inference, nominal/builtin annotation suffixes and later uses, input-origin suffix elision, affine owning cleanup; wrong-kind and excess arguments, unresolved phantom types, erased Copy/Sized/outlives obligations and missing required named-interface types reject. Defaults and const arguments are not qualified by this route. |
| Generic aliases/data | tests/semantics/generic_aliases.rs, tests/semantics/generic_data.rs | Mixed binders, positive conditional Copy/phantoms, impossible marker and bound rejection, Copy/outlives, erased obligations, inference, properties, layouts, recursion rejection, expansion preflight/DAG scaling |
| Generic functions/instances | tests/semantics/{generic_functions,sized}.rs; src/check/headers, src/check/body/effects, src/ir/instances | Whole-interface Sized kinds, unrestricted reference-only/phantom parameters, body-only bounds, Copy implication, native affine exchange/cleanup; unused bodies, frozen acquisition/receiver adjustment, bounds, known-actual owning envelopes through generic calls, shared exposure versus suspended aggregates, Shared frontiers within moved operands and during later operands, nested guards and alternative coexistence through fresh opaque results, ready local transport, same-T routes/slots, finite supported instances |
| Nested descriptor displacement | tests/semantics/nested_displacement.rs; tests/fixtures/lookup/{nested,nested-use}.vro; src/check/body/{outgoing,effects}.rs | Imported generic Link replaces its stored descriptor and retains two results across calls with nonstatic shared/exclusive fields; a same-interface helper swaps inner descriptors before lending. Finite declared pointee frontiers carry producer-checked Q and independent storage compatibility, not private-body precision. Checker-only controls retain actual old inner-slot leases after both carriers end, reject non-displacing long export and suspended-parent reinstallation, and preserve ordinary short receiver leases. This does not qualify general opaque-family lending or nested resource publication. |
| Joint current observations | src/check/body/capabilities/current/; tests/semantics/exchange.rs | Cross-arena joint equality, initialization/DATA correlation and independent borrow-free ownership factoring, compound-row transport against explicit worlds, retirement and conditional current-role invalidation, stale Loaded-name rejection, incremental marginals versus full projection, reduced supplier aggregation, three-slot replacement and surviving exchanged children; no general complexity or soundness claim |
| Finite whole-family contracts | tests/semantics/family_contracts.rs; src/check/families.rs; src/check/authority.rs | Changing-supplier branches and generic relay peers, fresh parent/slot suspension, header-equivalent retention and escaping guards, distinct T/U with equal closed types, readonly Copy paths, qualified nested lending and shared ownership proofs; no full hidden descriptor-write qualification |
| Opaque whole-value cleanup | tests/semantics/generic_cleanup.rs; src/check/body/effects/families_tests.rs; src/check/body/effects/finite.rs; src/check/body/cleanup/uses.rs | Native unbounded-T discard/chooser/overwrite, ordered record/sum/List disposal, absent/empty carriers, wildcard disposal and abandoned prepared owners; finite all-consumed generic calls preserve independent borrowed-buffer lease graphs through two arguments, whole-value swaps and two opaque fields of one known pair; both complete two-operand disposal orders use actual acquired-owner cleanup; native recheckout/backing reuse, partial forwarded-pair disposal while another pool retains its resident, and resident-backing and suspended-input negatives; hook-free handles compose through generic pair construction, nested/let-bound disposal, borrowed whole-value replacement and generic List disposal, with current-slot reuse and ending only one backing owner while its peer remains live; ordinary publication after generic forwarding or extraction alongside disposal of a separate hook-free family retains loans, with native current/historical reads; full/matching/grounded family evidence, concrete sibling cleanup versus held results, surviving publication loans and historical copies, scope/temporary/storage negatives; general hidden element-slot reconstruction remains unqualified |
| Finite whole-value choice | tests/semantics/borrowed_lease_choices.rs; src/check/body/effects/finite.rs; src/check/body/cleanup/uses/hooks.rs; src/check/families/{inventory.rs,tests.rs} | Native imported two-input T -> T choices preserve coupled borrowed-lease graphs through wrappers, payload swaps, repeated helper calls and whole-local replacement; both runtime choices permit later checkout of all original pools. T may be a complete List of leases, with one whole collection disposed and the other returned. Validated-prefix negatives reject both possible receiver accesses while the result remains held, and both backing mutations after result cleanup while pools still retain them, at exact B002 access spans. Additional reference/resource interfaces need their own qualification; partial opaque-list survival remains unqualified. |
| Optional whole-value survival | tests/semantics/borrowed_lease_optional.rs; tests/semantics/borrowed_lease_optional_choices.rs; tests/semantics/borrowed_lease_wrapped_optional.rs; src/check/body/effects/finite.rs; src/check/families/{inventory.rs,tests.rs} | Native imported one- or two-T inputs retain one original whole T or completely dispose all originals. Repeated swapped leases, mirrored Result payloads, both explicit disposal orders, ordered wrapper hooks, nominal result hooks, optional whole collections and borrowed absent-payload reuse of all original pools are covered. Copy originals, external Shared copies, empty and nested-inactive T remain distinct from absent T; retained receiver/backing conflicts and either suspended observing input reject at exact B002 spans even with a literal false control. One owned T can also return under nested hook-free record shells with Copy/borrow-free siblings: helper/inline/root-optional/mandatory controls, native imported one- and three-shell mirrored field/payload positions, exactly-once hooked whole-List cleanup, empty/inactive/Copy payloads and retained-wrapper/backing B002 spans are covered. Shell hooks, alternates with borrowing or cleanup and wider owner/reference interfaces remain outside that route. No partial opaque-list survival qualification. |
| Optional owned-sum choice | tests/semantics/borrowed_lease_optional_inputs.rs; src/check/body/effects/finite.rs; src/check/families/{inventory.rs,tests.rs} | Exactly two owned inputs of the same two-variant optional-T result type; native imported/repeated helpers retain either whole original sum, including initially absent entries, or dispose both in either order. Wrapper hooks, mirrored Result payloads, nominal input/result hooks and whole-List payload swaps preserve ordered cleanup and borrowed absent-arm reuse of all original pools. Empty/inactive/Copy payloads remain distinct from outer absence. Receiver/backing, suspended observing-input and outside Shared-copy negatives reject at exact B002 spans. Wider owner/reference interfaces and partial opaque-list survival remain unqualified. |
| Owned sum/product recovery | tests/semantics/borrowed_lease_recovery.rs; tests/fixtures/borrowed_lease_recovery/; src/check/body/effects/finite/owned.rs | Native imported two-pool `T,U -> Result[(T,U),Rejected[T,U]] -> (T,U)` success/refusal recovery, nested record envelopes and packaged results return both owners for explicit release and recheckout. Distinct rigid T/U keep the second pool available after its lease is released while the first lease remains live, even when the closed resource types coincide. Separate same-T recovery disposes the unused state exactly once on success or during refusal recovery without publishing a loan. Empty Lists, inactive inner values, Copy outside holders, concrete reference-bearing entries, borrowed Copy sums and plain reference-bearing call-produced sums cover population and provenance boundaries. Incompatible source/result case pairs still exhaust the shared alternative-work budget. Access to either receiver while its lease is retained, backing mutation after explicit release, and getter-view argument acquisition reject at exact B002 spans even with literal controls. Hook-free structural shells and at most two coexistent owners only; no partial opaque-List survival or broader resource-envelope qualification. |
| Three owned inputs | tests/semantics/result_recovery.rs | A generic function can retain one of three same-family owners. Native tests verify mutation through the selected loan and exact cleanup of the other two. All three backing places remain protected while the selected result is live. |
| Shared closed-data controls | tests/semantics/borrowed_lease_controls.rs; src/check/families/tests.rs; src/check/body/effects/finite/owned.rs | Native imported two-pool recovery with shared bool, affine scalar-record and anonymous record controls, both runtime choices, and explicit release after recovering or unpacking both owners. Control mutation while the outcome remains live shows that acquired argument descriptors do not attach their loans to the returned owners. Exact B002 negatives retain outside Shared holders, both pool receivers while held, backing returned to the pool by ordinary release, and acquisition conflicts for a control view into an owned argument. Shared-referent classification keeps nested Exclusive descriptors, opaque values and owning primitive resources outside this bounded Owned extension; no Copy promise on the referent or broader resource-envelope qualification. |
| Borrowed diagnostic recovery | tests/semantics/borrowed_lease_diagnostics.rs; tests/fixtures/borrowed_lease_diagnostics/; src/check/body/effects/finite/owned.rs | Native imported success/refusal covers shared scalar diagnostic references and owned diagnostic records with borrowed ByteView/TextView fields. Direct, nested, and packaged recovery return both independently typed leases for explicit release, recheckout and backing reuse. Recovery ends diagnostic loans independently of those owners; copied views outlive carrier storage, while independent T/outside holders still retain their real loans. Equal closed metadata/T types do not merge suppliers. Optional metadata relay checks known-source accounting without inferring absence or static data from an inactive source. The lease is returned on either tag; a separate non-publishing observer control covers the tag that disposes the owner and retains only its diagnostic. Nested ports retain stable issuance identities across result cases. Native message-view copies outlive consumed carriers; equal concrete view types remain distinct known/opaque suppliers. Native `indirect.vro`/`indirect_main.vro` and `indirect_optional.vro`/`indirect_optional_main.vro` ByteView/TextView variants copy message data through shared diagnostic references beyond local diagnostic and intermediate view slots, including present/absent metadata paths. Equal concrete diagnostic-reference types still do not merge known/opaque suppliers. Validated text loans end before backing can become invalid UTF-8, while live copies still reject mutation. Exact B002 negatives protect diagnostics/message backing, both held pools, backing retained after explicit release, outside copies and owned-argument acquisition. Native `joint.vro`/`joint_main.vro` ByteView/TextView variants preserve sibling-result authority across named helpers returning Exclusive owners with source-less message fields; exact B002 controls retain outside parent authority and either old message supplier. Dynamic optional owned messages accompany leases carrying views, with both runtime tags, explicit release and recheckout, and independent retained-backing negatives. Ten-optional-view batches cover both unused generic parameters and two actual opaque owners without metadata source/result case products. These Shared-diagnostic fixtures qualify hook-free shells, at most two coexistent opaque owners, closed metadata with transitively Shared descriptors and builtin shared views. Classification excludes nested Exclusive, opaque and owning-primitive referents plus owned hooked shells; borrowed observer coverage is below, not general resource-envelope qualification. |
| Mutable plain-data diagnostic recovery | tests/semantics/borrowed_lease_mutable_diagnostics.rs; tests/fixtures/borrowed_lease_mutable_diagnostics/{main,recovery,ports}.vro; src/check/families/tests.rs | Native imported two-pool success/refusal returns both independently typed leases for explicit release and recheckout. The caller reuses the diagnostic while both leases are still live. Direct Exclusive inputs and owned control shells preserve counters 101/111 and enum writes. Explicit child descriptors end without resurrecting transferred bindings. Joint Exclusive outputs in both Result arms remain usable beside an opaque T of the same concrete reference type; original metadata is reusable while T remains held. Exact B002 negatives protect pre-recovery diagnostics, both held pools, backing retained by a pool after release, real opaque suppliers, owned-argument acquisition and post-call tag-dependent loans. Strict plain referents need no Copy promise; writable Shared-message qualification is covered separately below. Opaque/owning-primitive referents and nested Exclusive descriptors remain outside this extension; borrowed observer coverage is below. |
| Writable Shared-message diagnostic recovery | tests/semantics/borrowed_lease_writable_messages.rs; tests/fixtures/borrowed_lease_writable_messages/; src/check/families/tests.rs | Native imported ByteView/TextView success/refusal updates messages and counters 101/111 while recovering both leases for explicit release, pool recheckout and backing reuse. Initially absent message slots with no known incoming view supplier qualify closed-source slot provenance without inferring a post-call tag. Ordinary release of an opaque lease-of-view returns its payload to its own pool, not the known diagnostic slot. Native swapped Shared-reference fields and conditional diagnostic targets copy data beyond local message/intermediate-view storage; matching opaque reference types retire independently. Exact B002 negatives retain both eligible message backings, copied views, both opaque suppliers, pre-recovery diagnostics, suspended pools and resource backing retained after release. Classification excludes Exclusive descendants, opaque/owning-primitive referents and owned hooked shells; no extractor or general resource-envelope qualification. |
| Borrowed observing-diagnostic recovery | tests/semantics/borrowed_lease_resource_diagnostics.rs; tests/fixtures/borrowed_lease_resource_diagnostics/; src/check/families/{inventory.rs,tests.rs} | Native imported ByteView/TextView diagnostic guards with Drop compose with two-pool recovery in both result branches. Whole-referent initialized replacement prints the displaced message once; descriptor retirement does not run the guard's own later Drop. Recovery returns both owners for explicit release and recheckout, independently of diagnostic counter reuse and post-scope backing reuse. Exact B002 controls protect live outcomes, both pool receivers, backing held by a pool after release, and copied views beyond guard cleanup. Drop-only backing negatives become accepted when only the observer hook is removed, protecting actual cleanup liveness without a later explicit message read. Cancellation before the final operand acquires a lease leaves the prepared lease's pool empty and the other pool available. The uncalled helper does not modify the observer, which prints its original message at its own cleanup. Classifier controls admit borrowed hooks through Shared edges but retain owned hooked-shell, Exclusive-descendant, opaque and owning-primitive exclusions. No harmless-hook inference, external completion promise or general resource-envelope qualification. |
| Optional continuing whole-value slot | tests/semantics/borrowed_lease_slots.rs; src/check/body/effects/finite.rs; src/check/body/cleanup/uses.rs; src/check/body/cleanup/uses/hooks.rs; src/check/families/{inventory.rs,tests.rs} | One exclusive two-variant optional-T slot, void result and Copy/borrow-free controls; native imported helpers preserve swapped lease pairs through repeated calls and mirrored payloads. Reference movement/disposal leaves original storage intact. Nominal Drop markers precede whole lease-collection cleanup, including empty-tag hook execution and borrowed empty-arm pool reuse. Absent entries, empty and nested-inactive T, Copy originals and external Shared copies remain distinct. Validated-prefix negatives reject receiver/backing conflicts, suspended observing payload acquisition and external Shared-copy mutation at exact B002 spans. Extra owner/reference ports, multiple optional slots and other escaping results remain unqualified. |
| Cleanup-free affine alternates | tests/semantics/borrowed_lease_affine_alternates.rs; tests/semantics/borrowed_lease_wrapped_optional.rs; src/check/families/{inventory.rs,tests.rs}; src/check/body/capabilities.rs; src/check/body/capabilities/identity.rs | Borrow-free alternates with no cleanup need not be Copy. Real imported Pool.new preserves exactly-once hooked whole-List cleanup and both original pools' reuse. Native root two-T choice, two optional inputs and a continuing optional slot compose with an affine scalar-record error, retaining present/absent tags and borrowed absent-arm reuse. Retained constructor results and resident backing conflicts reject at exact B002 spans even with literal-false controls. Concrete collection forwarding/disposal covers all four present/empty backing-pool combinations, with retained-receiver B002 negatives. Current-closure tests distinguish verified absence from missing DATA without granting ordinary alias or diagonal Q. Classification keeps borrowed, builtin-cleanup and custom-Drop alternates outside this bound. |
| Finite variant families/resources | tests/semantics/family_variants.rs; src/check/body/capabilities/invocation.rs | Native Result/custom-enum transport, conditional absence and error propagation, reachable empty-slot publication versus absent addresses, correlated whole-T slot permutations, distinct parameter colors, aliasing family/ordinary/ancestor writes retaining every backing loan; Result-based Pool/Lease checkout, getters, explicit release and detach with affine borrowed resources; a same-parameter pair returns both owners for ordered release, and re-checkout observes the corresponding items. Explicit disposal leaves the pool empty and destroys the payload once. Released backing and getter-storage negatives still reject; loop collection retains canonical absent schema behind a live pointer after its lexical owner moves, without laundering static validity; this finite route does not qualify concrete Ex multiplicity or execute the Option design specimen |
| Vacant finite family outputs | tests/semantics/family_vacancies.rs; src/ir/borrowing.rs | Native supplier-less empty/error outputs through generic identity/relay, nested nominal variants, borrowed instantiations, `?`, and cleanup; no private tag inference; both vacancy/supplied join orders and later slot population preserve backing loans; distinct rigid parameters with equal closed types; named/static absent-reference validity and borrow-free stores through helper-returned pointers; flat all-vacant collection cleanup, later real insertion and bounded recursive owned wrapping/destruction; source-less cycles and bottom-result factories remain rejected |
| Whole-family collection transport | tests/semantics/family_collections.rs; src/check/body/effects.rs; src/check/body/effects/families_tests.rs | Native List[T] forwarding through Result and `?`, affine Bytes and Shared-borrow Drop owners, empty-factory relay then population, rigid T/U distinction, and Ex-bearing actuals through opaque wrapping and destruction; a non-publishing hook reads a shared backing and updates a scalar, and ordinary publication after a generic pack/pop round trip preserves historical copies and retains the newly stored loan; native mutable forwarding/loop replay, insertion, whole-list exchange and displaced cleanup, multiple ambiguous destinations, distinct writable T/U with equal closed types; every eligible supplier and old member remains borrowed, including after unselected destination owners end; temporary/block-local publication rejects; concrete Ex class survives readonly views; native plain concrete Ex records/references, default-origin concrete helpers, mutation loops, whole-list exchange, nested whole-T sources and backing reuse; producer-checked joint-frontier minima use rigid last-receiver identity/bounds, not caller equality; native two-field Drop-bearing members survive helper/loop exchange, independent spare replacement and actual backing reuse, while published outside children still block acquisition; readonly writes, real child loans and supplier release reject; general post-hook recovery and Element/coarse hidden writes remain staged |
| Concrete factory composition | tests/semantics/concrete_factories.rs; src/check/body/capabilities/footprint.rs | Grounded concrete List/Result empty/error relays, later insertion into owned and incoming backing, repeated forwarding, actual terminal Drop and backing reuse; generic initialized exchange preserves new vacancy, permits refill with a displaced result held, and destroys actual old/new payloads once; private tags remain hidden, actual inserted/conditional supplied loans survive, local escapes and ungrounded recursion reject; model unions/joins preserve opaque provenance without addresses, unconditional DATA, Ex diagonal or parent/child peer permission |
| Mandatory opaque inventories | tests/semantics/referent_populations.rs, tests/semantics/hidden_descriptors.rs; src/check/families/{inventory.rs,tests.rs} | Native imported packet helpers contain generic whole-value forwarding and compose in caller loops; returned custom-Drop owners retain their pointers/counters until actual cleanup. Imported generic pair construction, mandatory enum wrapping/unwrapping, repeated pair permutations, optional-holder extraction and a mandatory-item/extra-list result preserve both owners; a known wrapper hook still executes; the returned owners publish explicitly and update their counters once at destruction, followed by backing reuse and historical-copy reads. Classification counts old and continuing direct mutable slots alongside owned inputs/results, separating rigid families, Copy bounds, variant minima/maxima, populations and nested reference limits; extra discarded values and clearable slots do not gain conservation. Known writable shapes still invalidate when opaque values are preserved; native initialized exchange retains current pointees of owners with real incrementing hooks, which run only at cleanup. Explicit disposal without publication still runs the scalar hook and leaves the slot's value unchanged. This is normal-return preservation within the current whole-operation closure, not purity or general hidden-effect precision. |
| Hidden family shape effects | src/check/body/effects/shapes.rs; src/check/body/effects/families_tests.rs; tests/semantics/family_effects.rs | Operational tag invalidation through mutable exposure and nested hidden Ex pointers, Shared clamp and unchanged hidden tags after hook-free opaque operations, distinct from directly writable shapes, native generic owning/exclusive/readonly routes; shape evidence alone does not reconstruct descriptor contents |
| Finite hidden descriptor reconstruction | src/check/body/effects/reachable.rs; src/check/body/effects/families_tests.rs; tests/semantics/hidden_descriptors.rs; tests/semantics/generic_cleanup.rs | Frozen compatible suppliers through owning/exclusive actual families, current-slot versus historical-copy targets, typed-absence versus retained-site history and missing DATA, conditional validity without absence, loaded-ancestor requirements, Shared no-write control, owning/borrowed late-supplier negatives; native readonly controls and ordinary publication after opaque transport preserve historical copies; not arbitrary hidden-writer qualification |
| Reference descriptors in patterns | tests/semantics/borrowed_parameters.rs | Native tuple/Option transfers, borrowed record slot aliasing, read-only guards, writable descriptor binding via let-else, catch payload transfer, and exactly-once discarded sibling cleanup. Checker negatives retain shared clamps, matching alternative permissions, affine extraction, conflicting loans, and custom-Drop field movement. Compiler and formatter reject the retired leaf prefixes. |
| Patterns/branching | tests/semantics/patterns.rs, tests/semantics/pattern_writability.rs, tests/semantics/integer_patterns.rs, tests/semantics/branching.rs, tests/semantics/matching.rs, tests/semantics/family_variants.rs | Native default-consuming and explicit shared/exclusive matching, descriptor transfer and reborrow, shared Copy-field binding, nested stored-descriptor layers, mixed whole-binding catchalls preserving owners/reference layers, single scrutinee evaluation and exactly-once cleanup, bool literal tests through value/shared/exclusive/nested-reference heads and generic selection, complete/duplicate bool coverage and dead-arm checking, per-leaf and declaration-default writability, shared/exclusive descriptor-slot rebinding versus referent access, generic replacement and loop cleanup, exhaustive native i8/u8 interval selection and all eight fixed-width boundary probes, overlapping/reversed intervals, late inferred versus default numeric widths, contextual whole/catchall results, withheld break values, and dependent/cyclic head selection, head evaluation once and generic affine chooser cleanup, owner-reuse and borrow-conflict negatives, consuming custom-Drop rejection; nested patterns, duplicates/privacy, immediate wildcard/remainder disposal, named-result and later-Drop conflicts, temporary-view boundaries, catchalls, impossible arms, exit order; bounds/gaps, unchanged numeric defaulting, generic/noninteger heads, source-checking of dead arms, and malformed range negatives; recursive match and declaration alternatives are qualified separately below; guards are qualified separately below |
| Irrefutable integer patterns | tests/semantics/range_bindings.rs | Native full-domain declarations for all eight fixed widths through value/Shared/Exclusive/nested-reference heads; later-use and dependent catchall width contexts; computed reference record heads and stored descriptors; one head evaluation, descriptor transfer versus reborrow, borrowed Drop-bearing nodes and ordered sibling cleanup; invalid bounds/default-width/refutable/generic cases and suspended access reject; declaration ranges remain irrefutable, while refutable variant-payload record tests are qualified separately below |
| Scalar payload patterns | tests/semantics/payload_patterns.rs | Native two-stage tag/scalar selection, all eight fixed-width extrema and u8 overlap sweep, bool coverage, empty/dead predicates, shared-clamped and transferred exclusive reference payloads, whole-payload fallback preserving descriptor layers, whole-head fallback and head evaluated once; generic affine chooser and exactly-once cleanup after failed candidates; independent width defaults, dependent controllers, escaping loop results, early unfiltered constructor context, and root catchalls after sealed variants; gaps/invalid bounds/type domains reject |
| Record payload predicates | tests/semantics/record_payload_patterns.rs; src/check/typing/matching/products.rs unit tests | Native conjunctive selection through nested record/reference projections before transfer or disposal; exhaustive u8×u8 first-match comparison, all eight integer-width extrema paired with bool tests, tag-failure control, one head evaluation, generic affine extraction, ignored-field cleanup and borrowed custom-Drop records; default, later-use and mid-walk multi-axis width inference, definitely remaining bool/signed/split-domain fallbacks without width guessing; diagonal coverage holes, reordered duplicate bool conjunctions, invalid/dead bounds, rigid generic types, owning custom Drop, shared mutation and borrowed-slot escape negatives; disjoint rectangle subtraction checked against a finite point-set oracle and a distinct implementation-budget diagnostic; recursive constructor qualification is separate below |
| Root record match arms | tests/semantics/record_match.rs; tests/semantics/patterns.rs | Checker product coverage, alias/explicit-generic patterns, empty and publicly uninhabited records, default/later-use/mid-walk width inference and inferred factory heads; native scalar selection before transfers/residual cleanup, one head evaluation, failed-candidate whole-owner fallback, generic affine extraction, stored-descriptor acquisition versus borrowed-slot lending, shared clamping, original multi-reference catchall layers, writable leaves and empty-record lowering without tag reads; root/nested privacy and gap/duplicate/bounds/source-checking/Drop/move/escape negatives; empty-head nominal-layout mismatches reject in root arms, payloads and declarations; formatter idempotence, attached comments and negative-bound prefixes |
| Recursive constructor patterns | tests/semantics/constructor_patterns.rs; src/check/typing/matching/products.rs unit tests | Checker conditional tag/product coverage, empty nested cases without erased siblings, deferred public inhabitation and ordinary later-use inference, and irrefutable single-payload declarations with head annotations and without invented never; native parent-tag-before-payload selection, failed-candidate whole-owner fallback, once-only heads, generic affine extraction, ordered residual cleanup, borrowed custom-Drop sums and acquired-versus-stored descriptor leases; gaps, refutable declarations, mismatched empty nominal shapes, owned Drop, invalid dead bounds, source errors, affine reuse, Shared mutation and slot escape reject; helper checks conditional padding and refreshed known worlds alongside the existing point-set oracle; scalar-only refresh work also reaches the distinct budget diagnostic |
| Recursive match alternatives | tests/semantics/alternative_patterns.rs; src/check/typing/matching/candidates.rs and src/ir/loans.rs unit tests | Joint scalar/tag/product coverage and same-name/type/writability/acquisition contracts, including invariant nominal/nested-reference origin rejection with ordinary standalone shortening retained and one warning per source site; ordered complete candidates without failed-attempt transfers, generic once-typed bodies, candidate-specific residual and named cleanup, native affine returns, typed-error exits, break/continue and replay, borrowed custom-Drop sums and detached stored descriptors; nested candidate order and inactive-choice cardinality checked independently, loan issuance separated across sibling paths and stable on replay; distinct static/body and nested operational work limits; declaration alternatives and guards have separate qualification below |
| Declaration alternatives | tests/semantics/declaration_alternatives.rs | Joint scalar/tag/product coverage after ordinary inference, unchanged numeric defaulting, conditional empty payloads and same-name/type/origin/permission/acquisition contracts; selected written order persists through later statements to original-scope cleanup; native earlier/selected/later and shadowed owner order, residue and temporary receiver cleanup before continuation, one head evaluation, generic affine return and disposal, ordinary non-void block/if/match/call results, protected returns and typed-error exits, loop break/continue with alternating candidates and loops within continuations, borrowed custom-Drop sums and acquired descriptor detachment; invariant/nested-origin, coverage, bounds, reuse, Shared mutation and slot-escape negatives; diverging initializers still check owned Drop ancestors, including leafless nested decomposition, and nonlocal initializer exits clean earlier owners; sequential continuation expansion reaches T010 and source warnings occur once; early-exit declarations and wider tuple/multi-payload shapes remain unqualified |
| Early-exit declarations | tests/semantics/early_declarations.rs | Structural noncontinuing else, earlier-name shadow resolution, unknown-T whole-head disposal before else, selected binding/residue/auxiliary cleanup, actual borrowed payloads, stored-loan/temporary-owner negatives, impossible success termination, impossible and width-dependent else loop-result isolation, scalar cleanup observation and backing reuse before else, generic calls only in else, return/propagation/labeled break/continue, and native/fmt paths. This does not execute the combined error-composition specimen. |
| Match guards | tests/semantics/match_guards.rs; src/check/typing/matching/products.rs | Shared provisional places with prospective body types, Copy/Shared receiver access, restored body writability, prospective aliases surviving completed calls and loop boundaries, rejected affine extraction/mutation and provisional-slot escape; direct and indirect referent lending, independent shared data and real stored-exclusive slot leases; retry-aware outer moves and disjoint histories, frozen bool before cleanup, scalar cleanup observation from a false guard's provisional borrow before fallthrough, generic affine ownership and opaque Bytes inspection; native ordered overlapping retries before acquisition, selected written cleanup, whole-head cleanup on return/error/break/continue, graph-node-specific loan targets, and calls instantiated only from guard expressions; guarded-only coverage and source errors reject; owning-reference shared reads and guard-local borrows retain actual current-holder access, while actual descriptor-slot expiration rejects escapes; selected cleanup cannot invalidate implicit guarded or unguarded arm-result views; predicate partitioning checked against a finite point-set oracle, retry growth reaches T010, source warnings occur once, and tested reference routes cannot be retargeted during guards; local CPU qualification, not a proof or cost/platform claim |
| bool cleanup regions | tests/semantics/bool_regions.rs | Native if/else and per-operand `and`/`or` cleanup order, skipped/nested operands, existing while-condition cleanup, frozen direct-load bool values despite hook mutation, scalar snapshots and backing reuse; outer prepared owners/reservations and owning branch results survive; abandoned condition preparation and RHS return/error exits clean once. Ordinary argument auxiliaries retain invocation lifetime. Separate explicit consuming publication in an `if` condition and the left operand of `and` retains caller-slot loans: native reads see the installed value, and checker-only mutations before those reads reject. |
| Conditional pattern selection | tests/semantics/branching.rs; examples/csv-report/app/main.vro | `if let` binding scope, omitted else, coverage warnings and unreachable else checking, format round-trip, and native cleanup before failure recovery versus after the consumer on success. `while let` exercises labeled continue and break, normal backedges, failed-pattern cleanup, live backing conflicts, and void/body binding restrictions. The CSV row cursor exercises repeated mutable `next()?` calls returning views of the input, including an empty field after a trailing comma at EOF. |
| Expression match arms | src/parser.rs; src/format.rs; tests/semantics/{match_guards,match_temporaries}.rs; examples/csv-report/app/main.vro | Comma required between expression arm and next arm; formatting preserves comments and mixed arm forms. Native guards retry before acquisition, generic tails transfer owners, and expression arms preserve head cleanup and prepared-argument order. CSV report exercises inference, exclusive lending and propagation in mixed arms. |
| Match-head regions | tests/semantics/match_temporaries.rs | Native pre-arm scrutinee disposal and surrounding-expression support cleanup, false-guard retry order, immediate borrowed-result consumers, independent copied-reference survival, earlier outer owners/reservations, nested heads and outgoing owners; return/error cleanup during head preparation and return/error/continue during guards; frozen selection despite hook mutation. Retained temporary-dependent views reject with head-cleanup context. This does not qualify every other control-head region. |
| Contextual enum patterns | tests/semantics/contextual_patterns.rs | Independently determined applied Enum/Result/builtin identity through references, products, aliases, later uses and sibling guard/body contracts; pending identity cannot establish coverage, binding acquisition or control results. Negative unknown/non-enum identities, case shape, fixed argument mismatch, origin invariance and access rules; native guarded retries, selected binding order and failed-head cleanup. Constructor expressions and unary constructor pointers are qualified separately below; declared generic defaults remain unqualified. |
| Contextual enum expressions | tests/semantics/contextual_constructors.rs | Applied Enum/Result/builtin construction through annotations, symbolic parameters/origins, nested cases, generic calls, later uses and propagation; unknown identity, fixed application/shape, alias bounds, ownership and actual origin/access negatives. Pending payloads cannot establish enclosing expression returnability or poison a diverging result. Native generic affine payload transfer, early return, error propagation, shared payload views and exactly-once cleanup; fmt write/check of the executed fixture. Named/multiple payloads and declared generic defaults remain unqualified. |
| Unary constructor pointers | tests/semantics/contextual_constructors.rs; examples/csv-report/app/main.vro; tests/native.rs | Native contextual, qualified and prelude constructors, later pointer context, generic enum application, exact payload width, moving actual Drop-bearing payloads once, and retained nonstatic exclusive backing. Empty cases remain values; an unused constructor taking `never` is harmless. Missing identity, wrong payload shape, alias Copy requirements and escaping invocation binders reject. The real CSV parser's `.map_err(.Syntax)?`, a saved-constructor refactor, a named converter and direct `catch` agree on success and on a malformed-input diagnostic. This does not qualify record constructors, unapplied generic items or closures. |
| Copy patterns under custom Drop | tests/semantics/drop_patterns.rs | Native i64 counter witness, Copy acquisition before hook mutation, all-Copy and empty decompositions, nested residual order and post-hook fields/tags in a loop, enum false-guard/alternative retries, borrowed referent preservation, generic Copy-bound scalar/view acquisition and declaration alternatives; empty/discard borrowed-field declarations and equivalent matches, alternative and early-else ownership handoff with exactly-once hook mutation and backing reuse; non-Copy extraction, later Copy specialization without a bound, consumed-source reuse and copied-view loan erasure reject. This qualifies the delivered i64 source, not the design witness's still-unsupported Usize/Self spelling. |
| Reference record patterns | tests/semantics/reference_patterns.rs; src/ir/inhabitation.rs unit tests | Native checked dereference paths through declarations and variant payloads; acquired versus borrowed holders and descriptor-slot leases; Shared clamping and leaf descriptor layers; empty and Drop-bearing borrowed nodes; ordered residual cleanup; explicit/alias/generic-identity contexts and native loop/if/match List-factory inference; checker-only possible/impossible result and reference-factory contexts; pending numeric-loop reference heads; moved, readonly, temporary, and overlong escapes reject |
| Borrowing/authority | src/check/authority, src/check/body, src/check/validity.rs, src/ir/borrowing.rs, src/ir/capabilities.rs, src/ir/incoming.rs, src/ir/presence.rs; tests/semantics/modular_calls.rs, tests/semantics/checking.rs, tests/native.rs | Current targets, typed-route extent and frozen validity versus issuance history: a void case adds an unrelated enclosing target at the same static site without changing captured addresses, availability or retained scopes; restoring the historical availability reader rejects that case. Retention versus actual data/permission, producer-checked conditional exclusive DATA/lineage and finite Shared DATA minima, native mutual-recursive relays and Shared slot forwarding, weak repeated-source rejection, normal-return recursive contracts without self-established DATA/lineage facts, IR-level member-relative variant exclusion through opaque graphs and referent observations, origin/access separation, joins and repeated-call/loop independence |
| Finite exclusive payloads/slots | tests/semantics/storage_validity.rs, tests/semantics/exclusive_payloads.rs, tests/semantics/referenced_payloads.rs, tests/semantics/exclusive_drop.rs | Slot-limited children and protected borrowed storage, shared copies preserving inherited guards, whole displaced descriptors, conditional presence, ancestor validity, readonly paths, finite choices, post-hook mutation; native header-equivalent descriptor rebinders acquire returned owners through a closed caller context without narrowing their possible suppliers, preserve actual cleanup ownership for either selected destination, allow current-slot use alongside eligible long owned results, and retain aliases and actual/possible result backings even after original owners end; source-call activation is qualified separately |
| Typed result envelopes | tests/semantics/result_envelopes.rs, tests/semantics/readiness.rs, tests/semantics/family_collections.rs; src/check/body/capabilities/{referents,identity,populations}.rs | Definition-level suspended-ancestor reacquisition, shared exposure, post-call mutation and fresh guards, helper/loop forwarding, sibling-store preservation, old-result snapshot fidelity, public projection versus slot authority, shared type-DAG validation and generic preparation; native duplicate readonly aliases through concrete/generic helpers and finite choices, later owner reuse and Drop, and rejection of later-child reads through returned observations without granting readonly writes |
| Returned pointee populations | tests/semantics/referent_populations.rs; src/check/body/capabilities/{referents,invocation}.rs | Native imported packet forwarding through a whole-value generic call and repeated concrete helper calls in a loop, followed by actual backing reuse; readonly writes, outside backing mutation and live-view carrier consumption reject. unit checks cover clearing stale pointee observations on overwritten invocation owners while preserving untouched owners; separate projected population readiness from canonical MAY targets, Exclusive diagonals and fresh children; and distinguish result-only holding permission from inverse authority, joint readiness, lineage and unqualified alias merges |
| Finite modular result boundary | tests/semantics/modular_calls.rs; src/check/body/capabilities.rs | Header-equivalent void helpers, definition-level ready-result obligations, result peers versus suspended parents, independent guards, mutually exclusive payloads and cross-slot branch outcomes, fresh guard/identity retirement, preserved whole-transport peers, directed current-parent-to-child permission without reverse or fabricated peer authority, and duplicate-source rejection, native imported split-parts helpers without returned-context threading, owning/fresh/optional/swap displacement negatives, native result-slot replacement and cleanup |
| Standard slice swap | tests/semantics/exchange.rs; [sort algorithm](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/basics/sort_algorithm.vro) | Both index orders exchange affine rows with shared borrowed labels, equal valid indexes do nothing, backing storage becomes reusable after cleanup, and Drop runs once per row. Shared access rejects; high, negative and empty equal indexes trap without unwinding. No claim of precise indexed access to embedded exclusive descriptors after exchange. |
| Indexed sibling-slice exchange | tests/semantics/exchange.rs | Native direct `swap` across split slices exchanges owned byte payloads of borrow-free affine rows and preserves exact Drop; same-slice aliases and unproved dynamic indexes reject. Does not qualify direct exchange of opaque or borrow-containing payloads over coarse storage. |
| Initialized exchange | tests/semantics/exchange.rs; tests/semantics/readiness.rs | Explicit owning reference inputs, independent outer/invariant embedded origins, nonoverlap, retained data, full incoming/displaced readiness rather than suspended-descriptor transport, captured addresses, late reads, cancellation before cleanup; native jointly usable returned targets with two-sided and asymmetric marginal address choices, without admitting actual overlap; native repeated helper calls on empty borrowed variants, owned scalar siblings, loop convergence and backing reuse; imported no-op/exchange helpers preserve independent fixed-data descriptor slots and whole reference-list populations under one rigid or declaration-equivalent storage origin; imported concrete nested descriptor-list helpers compose repeatedly and through a helper returning an empty list, followed by original slot/backing reuse; readonly getter writes and consuming a borrowed carrier reject, while unit checks keep conditional or one-way relations out of retained-slot closure and repeated lending limits out of finite metadata qualification; outside held/returned children still block access, cross-receiver children cannot escape their storage origin, and inverse data bounds or unrelated storage origins remain conservative |
| Drop/cleanup | tests/semantics/owned_headers.rs, tests/semantics/drop.rs, tests/semantics/borrowed_drop.rs, tests/semantics/exclusive_drop.rs, tests/semantics/referenced_payloads.rs, tests/semantics/branching.rs | Universal independent receiver origins, immutable-owner descriptor calls, native exclusive scalar siblings beside Shared-element lists and exclusive references to Shared-element lists, both routes' retained dependencies, plain descriptor-population cleanup, hook-before-fields, post-hook tags/contents, conditional initialization and retained cleanup loans across if/match/loop exits, conditional replacement and checked opaque-family consumption, lexical/parameter/element order, owned expression-statement acquisition and immediate cleanup, temporaries, early jumps/errors, no trap unwind |
| Explicit field publication | tests/semantics/exclusive_drop.rs | Ordinary consuming helpers install shared views into surviving slots without relying on Drop. Native calls preserve an old snapshot beside the new slot and publish before error propagation; legal scalar cleanup keeps its own exit ordering. Checker controls reject immutable slots, short-lived suppliers, and moving or growing a backing after publication while the slot is still used. |
| Recursive data | tests/semantics/recursive.rs; layout/inhabitation unit tests | Finite List-indirected trees/mutual data, transfer/destruction, infinite inline and unsupported borrowed-schema rejection |
| Empty container constructors | tests/semantics/allocation.rs; src/ir/presence.rs tests; src/check/authority.rs tests | `List[T].new()` and `Bytes.new()` through applied and alias type prefixes; inferred List elements in existing callers, empty `List[never]`, a generic List factory and a Bytes constructor pointer. Native Drop runs once after insertion and not for empty owners. List construction itself establishes an empty population; ordinary factory return types alone do not establish that fact. Free constructors and private initializer names are not visible. |
| List reservation with live members | tests/semantics/allocation.rs; native fixture (`tests/fixtures/allocation/borrowed_list_reservation.vro`); src/{check/headers/tests,runtime}.rs | Direct `try_reserve` on a nonempty List preserves affine members and their embedded loans through growth and typed overflow. Named preparation evaluates the count once and still permits a length read; live element views and competing backing accesses reject. The standard signature's checked implementation must delegate to the primitive. A native scalar-list function pointer still works without carrying the direct-call effect. Runtime fault injection covers both new-owner allocation sites and failed reallocation, then successful growth and one Drop of the original member. |
| Fallible List insertion | tests/semantics/{allocation,borrowed_lease_collections,resources_example}.rs; affine fixture (`tests/fixtures/allocation/fallible_list_append.vro`); src/runtime.rs | `List.try_push` is must-use. Direct named and dot calls transfer the actual affine or borrowing input, retain backing until disposal, and preserve the successful two-pool checkout trace. A scalar function pointer uses the ordinary interface. Runtime fault injection covers refused first payload allocation, metadata allocation and reallocation; the original input and prefix survive unchanged, and retry commits once. A full ZST list reports count overflow without changing its logical length. Instrumented native runs exercise Err payload transfer and retry, the records CLI's index-allocation error (status 2), and lease refusal with early pool re-checkout (status 5). The owned-buffer lease program and its moved-result refactor survive both initial allocation failures and refused reallocation on the second insertion; the owned Drop-payload fixture cleans each actual payload once in those runs. Matching a saved or moved refusal lets the caller release the rejected loan without ending prior list members. Checker controls reject re-checkout or backing access on success, preserve an unrelated loan published after insertion, and prevent an overwritten result from selecting the old effect. A later direct append with a fixed supplier can retain the pending binary choice. The three-lease allocator probe matches the early-match version on success and refusal: selecting the second refusal keeps the first and third leases, and the third refusal preserves its own exit status. Checker controls still reject touching the third backing and the second backing on success. More complex population writes can lose the refinement. |
| Non-publishing Drop: direct List append | tests/semantics/exclusive_drop.rs; src/check/body/publication.rs | Direct hosted and fallible insertion of borrowing elements into a surviving List rejects inside a custom hook, including qualified calls and a rebound destination. Native hooks can still append borrowing values to a dying field and a local List, and scalar values to a surviving List. Ordinary explicit consuming append still runs. This does not qualify arbitrary stores or transitive calls. |
| Non-publishing Drop: descriptor assignment | Native fixture (`tests/fixtures/drop/descriptor_assignment.vro`); tests/semantics/exclusive_drop.rs; src/check/body/assignment.rs | Assigning a reference or view to surviving storage rejects at the destination, including projection through a stored `mut`, a rebound alias, and a choice between dying and surviving slots. An exclusive descriptor extracted from a dying field still cannot be installed externally. Direct assignment in a dying field and through a local alias runs and can update an external scalar. |
| Non-publishing Drop: aggregate assignment | Native fixture (`tests/fixtures/drop/aggregate_assignment.vro`); tests/semantics/exclusive_drop.rs; src/check/body/{assignment,publication}.rs | Assignments to a surviving record with a reference field, `Result[T, i64]`, and bare opaque `T` all reject with `B005` at the target. The native hook moves an actual borrowing payload through a local and its dying field, assigns an external borrow-free record, and observes one outer write and one payload cleanup. |
| Non-publishing Drop: implicit declared slots | Descriptor fixture (`tests/fixtures/drop/cleanup_slot_effects.vro`), family fixture (`tests/fixtures/drop/cleanup_family_slot_effects.vro`); tests/semantics/exclusive_drop.rs; src/check/call_header.rs | An observing hook releases its backup loan at cleanup without retargeting a surviving descriptor or a bare or optional opaque slot. Actual ordinary publication still changes a caller's pointer, retains the new backing and preserves an older copy. Exact `B002` controls cover mutation before implicit cleanup and after ordinary publication while the new pointer is live. Native traces include an outside counter and tag update, unchanged surviving family contents, and a child hook reading its dying field after an enclosing hook changes it. Hidden actual-family stores have separate coverage below. |
| Non-publishing Drop: implicit hidden actuals | Native fixture (`tests/fixtures/drop/cleanup_hidden_actuals.vro`); tests/semantics/exclusive_drop.rs; src/check/body/effects.rs | A generic outer hook leaves a hidden child observer's caller slot unchanged; both hooks run once and the backup is reusable. A hidden child hook can still pop one member from a surviving borrowing List. Ordinary publication via a generic callback retargets a separate slot and preserves an older copy. Exact `B002` controls cover mutation before the nested cleanup and while the callback's new backing is live. |
| Non-publishing Drop: possible cleanup targets | Selected List fixture (`tests/fixtures/drop/cleanup_address_shapes.vro`), member-presence fixture (`tests/fixtures/drop/cleanup_absent_members.vro`); tests/semantics/exclusive_drop.rs | A hook pops from the runtime-selected borrowing List. Checker-only controls reject stale backing reuse after a later pop and scope exit with a suspended receiver. A forwarded empty collection runs no member hook; a present member pops once and blocks caller access until cleanup. These checks do not depend on transport of loans into surviving slots. |
| Non-publishing Drop: initialized exchange | Native fixture (`tests/fixtures/drop/initialized_exchange.vro`); tests/semantics/exclusive_drop.rs; src/check/body/exchange.rs | Replacing an external descriptor slot or swapping with one on either side rejects at the surviving destination. Typed replacement and a rebound destination also reject. Native controls exchange actual reference values in dying fields and locals, write external scalars, and transport loans through ordinary exchange outside Drop. General assignment and transitive calls remain separate. |
| Hosted List growth and injected refusal | tests/semantics/allocation.rs; allocator refusal fixture (`tests/fixtures/allocation/native_list_oom.vro`); preflight fixture (`tests/fixtures/allocation/native_list_capacity.vro`) | Native hosted reserve and append return void, also through ordinary function values. A test allocator refuses one actual reallocation in the embedded runtime: typed refusal returns the live affine item with its Bytes, exclusive backing and exactly-once Drop; retry inserts it after the original prefix. Both hosted primitives terminate without cleaning the item or existing elements. Bulk copy reserves before copying anything; refusal leaves both operands intact and hosted bulk growth traps on the same refusal. Count overflow for zero-sized elements and element-layout overflow are distinct from OOM. Negative requests and hosted overflow trap after operand effects without unwinding. Checker negatives cover retained loans, self-overlap for bulk copy, must-use fallible results and private primitive privilege. |
| Owned List tail extraction | [Explicit-release List](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/resources/explicit_list.vro), native fixture (`tests/fixtures/list_pop.vro`), tests/semantics/list_pop.rs, src/runtime.rs | Native LIFO transfer of the actual owner, including padded and zero-sized owners, emptiness, untouched capacity and ordered residual drops. Checks separate the extracted lease from its peers and permit pool reuse after draining the list. Unordered exclusive and nested members, selected receiver addresses and an imported generic wrapper execute. Checker controls retain live views, original backing, replaced elements and new insertions after a saved None; the same-signature skip wrapper gets no exact emptiness guarantee. Runtime tests check no allocation and no drop during extraction. |
| Non-publishing Drop: call reach | Native fixture (`tests/fixtures/drop/transitive_calls.vro`); tests/semantics/exclusive_drop.rs; src/check/body/{functions,publication}.rs | Named and `fnptr` calls reject at the call when a surviving writable slot can hold loans, even through an owned envelope or a dying slot's embedded descriptor. A harmless body and a terminal return do not waive the check. Opaque operands fail closed without a suitable public bound. Native helpers can still write dying and local descriptors, read through shared access to an exclusive field, handle absent payloads, use Copy-bounded opaque values, and update an outside scalar. An abandoned invocation does not perform the call. |
| Bounded buffer append | [Resource caller](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/resources/main.vro), [append helper](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/resources/buffer.vro), tests/semantics/resources_example.rs | Length-policy refusal precedes reservation and returns the actual lease; retry, helper forwarding, explicit release and recheckout preserve the backing buffer. Detaching transfers the actual descriptor beyond pool metadata. Checker controls reject backing mutation after release, detachment with a live getter and checkout while a refusal still holds the lease. Before the explicit-release migration, disposable native fault injection refused the first payload and metadata allocations independently (status 3, after the policy refusal). Refused growth of a nonempty buffer returned the typed allocator error with the prefix intact; retry with that lease committed once. The canonical `extend_from_slice` implementation, an extracted helper, and the prior reserve-then-push loop agreed on those outcomes. |
| Fallible bulk byte append | std/alloc.vro; tests/semantics/allocation.rs; src/backend/mlir/tests.rs; src/runtime.rs | `Bytes.extend_from_slice` works as a method or ordinary function pointer. Emission calls one bulk runtime operation rather than pushing each byte. Runtime fault injection checks both initial allocation failures, refused reallocation with identical payload pointer/capacity/prefix, and a complete nonallocating append after reservation. Empty append does not allocate; live overlapping views, the retired `try_extend_from_slice` alias and the private primitive reject. |
| Fallible single-byte push | std/alloc.vro; tests/semantics/{allocation,member_cleanup}.rs; src/backend/mlir/tests.rs; src/runtime.rs; examples/resources/{line,batch,main}.vro | `Bytes.push` is must-use, works as a method or ordinary function pointer, and has no trapping overload or `try_push` alias. Emission uses one `k_rt_bytes_try_push` call rather than separate reserve and push calls. Runtime fault injection covers empty payload/metadata refusal, refused reallocation with unchanged owner/data pointer/capacity/prefix, retry, amortized growth, and zero-allocation insertion into reserved capacity. `Line.new` pre-reserves the final LF so `finish` and `Drop` remain allocation-free; helper and direct callers reuse the borrowed buffer on constructor refusal and append LF once on retry. |
| Collections/allocation | tests/semantics/collections.rs, tests/semantics/sizes.rs, tests/semantics/allocation.rs, tests/runtime.rs | Native int counts/indexes distinct from fixed-width integers and u8 elements, negative/high bounds before addresses, aligned growth, zero-sized counts bounded by int.MAX, negative-capacity traps without unwinding, positive count-overflow refusal preserving contents, empty no-allocation, Bytes reserve payload/metadata refusal and insertion promise; native bulk append and single-byte push preserving contents, order, and public-field PushError construction as qualified above |
| Slice reference foundation | tests/semantics/slices.rs; tests/fixtures/native/slice_references.vro; src/backend/mlir/layout.rs; standalone src/runtime.rs tests | Native shared/exclusive List views and int lengths; empty/never/zero-sized referents; unrestricted reference identity, thin versus fat generic nominal fields, indirect fat-reference arguments/results, stored/returned reborrows and frozen callees; affine descriptor exchange/joins, exact element cleanup and full-expression temporary cleanup after length reads. Owner reuse/destruction, actual stored-backing mutation, temporary view escapes, readonly/affine misuse, continuing reference-storage escapes and all owned Slice layouts reject. This does not qualify indexing, element getters, splitting, or byte aliases. |
| Checked shared subslicing | tests/semantics/slice_lookup.rs | Native generic helpers call `Slice[T].slice` and `try_slice` through function values and compose with `Slice[T].get` on affine rows. Covers element stride, empty/ZST/never slices, the bounds trap, bounds recovery before mutation, and actual row cleanup. Checker negatives retain the backing loan and reject a temporary escape and a stored exclusive descriptor origin escape. |
| Slice splitting | tests/semantics/{split_at_mut,function_values}.rs; tests/fixtures/splits/; src/backend/mlir/tests.rs; src/check/authority.rs | Generic exclusive referent partitioning, imported wrappers, tuple transport/projection/destructuring, nested splits, retained sibling elements, affine Drop and nonstatic borrowed rows; finite int/closed-Drop function pointers; real descriptor-slot leases, readonly/parent/backing conflicts and unrelated dynamic indexes; captured nested-index stability through direct, slot, borrowed-pattern, helper and pointer routes; nested descriptor guards without sibling-storage confusion; native receiver-before-mid effects, RHS-first writes and cancelled-prefix cleanup; empty/never/void/ZST counts, mixed alignment, exactly-once element cleanup and invalid-mid/empty-child traps. Emitted bounds dominate offset/address formation with no allocator/element effects. Checker-only source-less producers publish no DATA/conditional DATA/derived facts. Ownership/lifetime negatives identify the conflicting operation, not only its diagnostic code. Borrowed repeated function-pointer annotations retain T010 at type admission, before adaptation to a split helper. Optional lookup and the bounded source cursor are qualified separately below; trait-based iteration and finer post-write Element summaries remain unqualified. |
| Optional List lookup | std/slice.vro; tests/semantics/slice_lookup.rs | Dot and associated calls borrow an affine row without an explicit view. Native `List.get_mut` infers the element type from use, alongside explicit `List[int].get_mut`; an unconstrained prefix diagnoses the missing type argument. Native empty, negative and high indexes return None; Some permits mutation and retains storage, None permits growth, and each row drops once. Growth with a live potentially present exclusive result rejects. |
| Ordinary Option and optional Slice lookup | std/{option,slice}.vro; tests/semantics/{option,slice_lookup}.rs; tests/fixtures/lookup/; src/check/body/capabilities/referents.rs | Ordinary nominal identity, shadowable prelude names, explicit empty-case patterns versus bare-name bindings, Sized formation and conditional Copy; native affine payload cleanup and as_ref/as_mut borrowing/None behavior. Source get/get_mut bounds, ordinary/static methods and closed int function value; Some backing retention, None release, readonly and true descriptor-slot lease controls. Imported generic cursor retains successive elements across calls and exhausts before backing reuse, with affine Drop, nonstatic shared/exclusive-reference rows, logical ZSTs, empty never and tuple elements. Native receiver capture before index effects, owned-descriptor retargeting, cancelled-prefix cleanup and no element destruction on None; ordinary borrowing-referent Cell exchange retains long results across current-slot replacement. Frozen-write units distinguish bidirectional peers from one-way/alias writes, freeze addresses across retargeting and revoke old protection at replaced coordinates. Source-less generic group probes publish no DATA/conditional DATA/derived facts. Further Option adapters, general nested lending and Iterator/for remain unqualified. |
| Standard preconditions and Option resources | std/{core,option}.vro; tests/semantics/{preconditions,option_resources,option}.rs; tests/fixtures/option_resources/ | Ordinary eager/shadowable assert and closed function values, argument cancellation, keyed primitive trust and explicit-import deduplication; consuming unwrap transfers affine payloads and references through ordinary enum methods/aliases. False assert and None unwrap (including never payloads) trap with standard-source locations and no unwind. Imported generic Option Pool/Lease returns ready borrowed resources through explicit release, preserves mutations across checkout, detaches without refilling, and destroys affine nonstatic-key payloads once. Backing retention, live getter/metadata leases, shared writes and escaped descendants reject during checking only. This qualifies the current-spelling resource API, not the full pipeline, repeated opaque effects or general lending. |
| Borrowed byte-line cursor | std/bytes.vro; `byte_lines_views_outlive_the_cursor_and_preserve_exact_delimiters` in tests/native.rs; examples/log-summary | Native consuming and borrowed loops, early break followed by explicit `next()`, retained lines after cursor destruction, exact CR bytes, empty lines, final LF and repeated exhaustion. Checker rejects mutating the backing while a line remains live. |
| Log summary and byte splitting | examples/log-summary; `log_summary_counts_levels_and_reports_invalid_lines` in tests/native.rs | Native file/stdin paths, borrowed split views, insertion-order counts, empty input and messages, unterminated final line, and invalid records without partial output. |
| Owned log totals across files | [Batch CLI and tests](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/README.md#combine-several-log-files), `log_summary_batches_release_input_and_keep_first_seen_order` in tests/native.rs | Replaced and dropped input owners do not affect retained keys. Parse and level-limit refusals preserve all existing totals and publish no new names; later files can use the unclaimed slots. With `--skip-rejected`, the CLI reports both refusals and prints only accepted counts in first-seen order. Default mode withholds stdout on refusal; an I/O error stops either mode. A disposable near-overflow fixture checked that a staged key and earlier count update are discarded on overflow. No injected allocator refusal in this route. Two files totaling over 1 MiB passed the per-file-limit control. |
| Eager Option fallback | std/option.vro; tests/semantics/option.rs | Native destructor trace distinguishes eager fallback evaluation, destruction before a Some result returns, and transfer on None. Checker negatives protect the returned reference's backing on both paths. |
| Owning Option-to-Result conversion | std/option.vro; tests/semantics/option_ok_or.rs; tests/fixtures/option_resources/ok-or.vro; src/check/value_types.rs | Ordinary generic ok_or, eager construction on both tags, same-concrete-type affine input/error tickets with distinct owner colors, actual payload transfer and exactly-once cleanup; receiver-first evaluation, early-return/Result-propagation cancellation, and argument trap without unwind. On Some, cleanup of the unused error lease leaves its pool empty while the independent exclusive success payload remains usable. Err returns the actual lease, which can be released and checked out again. Optional Slice lookup composes with typed Result propagation; closed enum/alias method function values retain separate type/method arguments, while misplaced constructor arguments still reject. Moved errors, live descriptor slots, retained backings and local-error escapes reject checker-only. This does not qualify deferred consuming closures or the complete error-composition specimen. |
| Scalar byte literals | src/lexer.rs; tests/semantics/byte_literals.rs; tests/fixtures/byte_literals/decimal.vro | Printable ASCII and every two-digit hex byte, exact escapes, malformed/suffixed/UTF-8-boundary rejection; fixed u8 through generic inference and shared-reference/mixed-range patterns; selected-width/rigid-parameter/widening and temporary-static negatives; native decimal-byte parsing, all-byte classification, generic affine choice with actual owner cleanup, explicit widening, wrapping and checked overflow. This current-spelling caller does not execute the larger numeric/document specimens or qualify named constants/defaults. |
| Bytes/text | tests/semantics/{static_views,text_validation,slicing,text}.rs | Strict UTF-8, offsets/precedence, source loans, private Text, same-storage conversion, and invalid-owner recovery. The native Text fixture copies a Unicode suffix before appending it back and uses the independent copy after transferring the original backing. Live overlapping views and escaped views still reject. |
| Text copy and builder allocation policy | std/text.vro; tests/semantics/text.rs; native allocation fixture (`tests/fixtures/text/allocation_policy.vro`) | A test-only allocator in the staged runtime refuses the payload, Bytes metadata and Text metadata in `try_from_view` and `try_compact`; each returns `.OutOfMemory` and retries successfully. Recoverable builder growth preserves the prefix on reallocation refusal, and `try_reserve` reports overflow before allocation. Hosted copy, compaction, reserve, append, within-buffer append and freeze terminate at refusal without running a later statement or the caller's Drop. Hosted overflow, negative reservation, and invalid within-buffer ranges have distinct trap controls. |
| Text freeze and recovery | render fixture (`tests/fixtures/text/freeze_recovery.vro`); tests/semantics/text.rs; `text_freeze_refusal_preserves_bytes_and_unique_recovery` in src/runtime.rs | The runtime allocator test verifies the exact Bytes handle, pointer, length, capacity and contents on metadata refusal and same-buffer retry. The native allocation fixture covers both `try_freeze` and `Text.from_bytes`: retry uses the typed error's returned owner and its reserved capacity without freeing, growing or replacing the original Bytes before success. Explicit aliasing allocates nothing and blocks recovery until the other owner drops; unique recovery allocates nothing, and final release frees both backing and buffer. Freezing with a live builder view rejects. |
| Static-backed Text | cache replacement fixture (`tests/fixtures/text/static_backing.vro`); tests/semantics/text.rs | One owning slot accepts a static label and a managed replacement, with each entry dropped once. A static literal slice and nested ranges preserve UTF-8 and embedded NUL; static full or partial spans refuse byte recovery even when empty. Borrowed views from either backing cannot be promoted to static. Disposable macOS arm64 probes of inline and extracted construction blocked allocation and managed Text calls across static construction, sharing, slicing, recovery refusal and cleanup. Copying the same label returned typed allocation refusal and succeeded on retry. |
| Owning text ranges | reload fixture (`tests/fixtures/text/owning_ranges.vro`); tests/semantics/text.rs | A cached span and its nested range survive replacement of an 8,192-byte document. Sharing preserves the span. `try_compact` copies that span: after the shares are released, the original Bytes can be recovered and modified while the compact copy stays live. Hosted compaction of static text and recoverable compaction of an empty span also produce independently recoverable buffers. Whole-buffer recovery refuses until all retained ranges (including empty ranges) are released; a unique partial span still refuses. Relative bounds and scalar errors, the trapping form and loans from a retained owner have separate controls. Disposable macOS arm64 probes exercised both inline and extracted calls: allocation refusal scoped to capture leaves the owning-range route at zero allocator attempts, while a compact copy returns typed refusal and succeeds on retry. The independent copy permits immediate recovery while the cache is live; a borrowed slice rejects at replacement. |
| Named bounded file input and UTF-8 traversal | [CLI](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/text-records/README.md), `bounded_text_records_cli_validates_before_traversal` in tests/native.rs, `named_file_read_checks_arguments_once_and_returns_an_independent_error` in tests/semantics/io.rs | Real file entry checks exact/over limits, missing input, no output after UTF-8 or syntax refusal, closed stdout and ordered row values. An independent native call checks written-order named arguments, one path projection, and a NUL refusal surviving path destruction. |
| Borrowed-key job queue | [Job queue](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/job-queue/README.md), its project test and [Rust control](../comparisons/rust/controls/job_queue.rs) | First-match and equal-range lookup by either runtime-selected field over owned jobs. The project reuses one query buffer, keeps both ranges after the sorted view ends, and resorts only after last use. Early resort is B002 (Rust E0499). A disposable macOS arm64 run checked 200 CLI queries against an independent stable filter, including exact UTF-8 bytes, empty input, and a full equal-key catalog. No generic result-key referent or arbitrary pure callback guarantee. |
| Checked two-element borrowing | tests/semantics/split_at_mut.rs; [bike trips](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/route-query/README.md#move-a-bike-between-stops) | Both index orders, empty/range/equality refusal, distinct logical zero-sized slots, parent reuse, and a B002 conflict with either live child. The project trip moves one affine bike between docks while retaining an earlier path. |
| Fixed-topology shortest path | [Route query](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/route-query/README.md), tests/semantics/route_query.rs | The real CLI checks deterministic shortest paths, known but disconnected nodes, bad endpoints and input, and the file limit. The declared project test keeps an owned route across queries, graph replacement and source teardown, and fills the fixed queue and path to capacity. |
| Streaming stdin and incremental P5 inspection | [PGM project](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/pgm-inspect/README.md#read-p5-in-chunks), tests/semantics/{pgm,io}.rs, standalone runtime | The real stdin CLI keeps a fixed refill buffer and matches independent whole-file expectations for maxval 1, 127 and 255. The cases distinguish header/raster EOF, input limits, trailing input, a bad maxval, and an out-of-range sample with its absolute byte offset. The scanner checks every split of both a max-255 and a max-127 image, including ASCII header whitespace, empty chunks, and refill while the owned summary remains live. It also checks every proper prefix of the max-255 fixture and terminal refusal after a bad sample. A read error is not EOF. The byte-slice bridge and extracted helper retain actual backing; a conflicting refill rejects. |
| Consecutive P5 captures | [Series CLI](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/pgm-inspect/README.md#compare-consecutive-captures), tests/semantics/pgm.rs | A single buffer preserves the second header after the first image and lets the first owned report survive later refill. The series prints while stdin is still open and preserves earlier reports on a truncated second image or stray byte between images. Empty stdin is clean EOF for the series and truncated header for the exact reader. No generic reader or resynchronization after parse failure. |
| Continuing policy over validated rows | [batch test](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/text-records/tests/batches/main.vro), `text_records_project_preserves_policy_and_writer_refusals` in tests/native.rs; tests/semantics/mutable_callable_bounds.rs | Interleaved plans keep their own state. Sum overflow keeps the prior row's totals and the spent slot, with no later invocation. Parse refusal bypasses the policy. A nonzero-slot relay preserves reordered shared receiver backings, rejects an early update to either backing, and does not retain an independent request view. |
| Hosted numeric report with staged Write refusal | [CLI and Write-only test](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/text-records/README.md); tests/native.rs, tests/semantics/traits.rs | The real CLI writes exact totals for different inputs and nothing on document or summary failure; a broken stdout reports `IoError.Write`. A generic forwarding helper retains the actual sink error through a record field, stops on a partial Count or Sum refusal, and does not flush. The caller reuses its summary at a fresh sink and keeps its document and policy. Early mutation of the returned error's backing rejects. General `print_to` and same-sink retry are not exercised. |
| Exact report suffix retry | [Delivery test](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/text-records/tests/delivery/main.vro), tests/native.rs, tests/semantics/traits.rs | Encodes once, then exercises cumulative progress through a generic forwarding helper. A short success followed by zero, partial or full acceptance with error preserves the actual error and writer. Resumption offers only the suffix; full acceptance and empty input make no new call. Zero success stops; negative or excessive progress traps before handling the status. The returned error retains the writer's actual backing, not the request. Unsupported extra writable requirements reject. |
| Explicit buffered report completion | [Delivery test](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/text-records/tests/delivery/main.vro) | Acceptance leaves downstream empty. An explicit flush delivers 8 bytes and refuses; retry delivers only the remaining bytes without a new report offer. Full downstream acceptance with refusal keeps the error and leaves no bytes to re-offer. A stalled drain stops after 3 accepted bytes and retries only the suffix. A sticky sink failure returns the original borrowed token with zero new progress or attempts, even after the port's token is changed. Dropping before flushing or after a partial drain preserves the observed downstream bytes and attempt count. This is an in-memory writer, not general `Output` or host durability. |
| Parsed document reload | caller (`tests/fixtures/text/parsed_reload/main.vro`), [document module](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/text-records/document/lib.vro); tests/semantics/text.rs | An indexed offset parser refuses the second row with `MissingNewline(16)`. Direct lexical recovery and an extracted `reload` (with a concrete `.map_err(.Rejected)?` wrapper) check unchanged document/cache, repair the refused bytes and publish the retry. The 8,192-byte old buffer can be mutated and dropped while the three-byte compact cache is live. Checker-only B002 controls keep an old view live across `replace` or across exclusive helper entry, even for malformed input. Disposable macOS arm64 traces matched explicit `match` controls: the partial row list dropped before repair, the refused and old Bytes kept their handles, data pointers and capacities, and the old index and remaining owners dropped once. This qualifies syntax refusal, not injected allocator refusal or the full specimen. |
| Document row cursor | caller (`tests/fixtures/text/parsed_reload/row_cursor.vro`), [document module](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/text-records/document/lib.vro); tests/semantics/text.rs | Direct `Iterator.next` calls and an extracted `mut Rows[origin doc]` helper return two rows in source order (duplicate keys, a multibyte value and an empty value), then repeatedly return None. Both rows outlive cursor cleanup and each independently blocks replacement with B002. The concrete helper and earlier traced routes remain controls for the bound helper below. After the loans end, the replacement argument reads the old document before publication; the caller recovers, mutates and disposes of the actual old buffer. The same caller using the inherent `next_row` passes the native control. A disposable macOS arm64 trace checked both call forms, direct and extracted: all 17 events occurred in order, including four slices of the original backing, the same old handle/data/capacity at creation and reuse, and one drop per buffer and offset list. The earlier inherent trace at `1fab5f5` also matched indexed lookup. The earlier trace does not qualify the bound route, loop syntax, or the full specimen. |
| Concrete trait calls | tests/semantics/traits.rs | A member import activates dot lookup, while a module alias allows qualification without activating its traits. Inherent methods and callable fields take precedence; ambiguous names reject before arguments can choose an implementation. A named-argument trace observes written evaluation order, delivery by the trait's labels, and one Drop for a returned affine associated item in each of the dot and qualified routes. An explicit method-origin argument reaches a borrowed result. Checker-only controls reject orphan and overlapping implementations through aliases, unconstrained origin binders, incomplete or incompatible implementations, stronger input bounds, and an equation that cannot be formed throughout the implementation domain. |
| Inherited override signatures | Counter fixture (`tests/fixtures/traits/inherited_signature.vro`); tests/semantics/{traits,exclusive_drop}.rs | Bare and mixed signatures use the checked requirement's types and origin relationships, even when an alias hid an input origin. Overrides bind local names; calls keep the requirement's labels and defaults. The formatter preserves explicit `-> void`, which fails with T001 on a value-returning requirement. A bare `Drop` receiver still rejects publishing a loan with B005. |
| Function trait bounds | bounded helper (`tests/fixtures/traits/requirements/forward.vro`), native caller (`tests/fixtures/traits/requirements/main.vro`); tests/semantics/traits.rs; tests/inspect.rs | Imported `I: Iterator` requirements check both concrete inference and rigid forwarding. The caller drops an affine ticket once through the returned cursor, with B002 before the drop and successful backing reuse afterward. A fixed function pointer calls the same helper on `Once[bool]`. Checker-only controls reject an unimplemented type at a call and at pointer formation, a same-named but distinct bound, and a private trait in a public signature. Tool-free inspection preserves the imported trait alias in text and JSON. Dispatch and `I.Item` are not exercised. |
| Rigid associated types | affine item relay (`tests/fixtures/traits/projection/main.vro`); tests/semantics/traits.rs; tests/inspect.rs | A nominal witness fixes `I.Item` from an explicit argument or a separate typed operand, including a mutable cursor. Shared borrowing and exclusive reborrowing wait for that equation; unrelated origins reject with B003. Native controls retain independent result context and written operand order; pending calls do not invent loop exits or propagation errors. A borrowed affine item crosses imported relays and retains its backing through Drop. The reordered head maps both type and origin arguments. Pointer formation still requires explicit selection. Inspection shows the projection in types, not as a binder. No method call through a bound. |
| Parameterized trait implementation | owned cursor (`tests/fixtures/traits/once/main.vro`), implementation (`tests/fixtures/traits/once/cursor.vro`); tests/semantics/traits.rs | An imported `impl[T] Iterator for Once[T]` displaces an `Option[T]` and transfers the actual affine ticket. Both inline and extracted `pull[T]` calls retain its backing view past cursor teardown, leave the cursor repeatedly exhausted, and let the caller mutate the returned owning payload. Each Drop reads the backing and writes one `release: Owner` line before backing reuse. The inherent-method control has the same output. Disposable macOS arm64 traces match nine events in each route: both Bytes keep their handles, pointers and capacities from creation through mutation and disposal, and Drop reads the original backing before it is reused. Moving the backing write before Drop rejects with B002 in both routes even after the last explicit view use. Checker controls cover type-binder bijections, overlap through reordered aliases, equations that require extra bounds, proving an equation from the nominal's Copy bound, and rejecting borrowed extraction even when only a Copy instantiation is called. Disposable native probes also passed for an alias-reordered type/origin head returning `(ByteView[origin tag], T)` and for `T` as an exclusive descriptor transferred from `Once[T]`. Early writes to their backing rejected with B002. Those concrete controls know `Once[T]`, independently of the bound helper below. |
| Bound cursor calls | owning cursor (`tests/fixtures/traits/once/main.vro`), document rows (`tests/fixtures/text/parsed_reload/row_cursor.vro`), permuted override (`tests/fixtures/traits/bound/permutation.vro`); tests/semantics/{traits,text}.rs | A checked one-step relay selects the exact trait requirement and passes the original activated receiver. The `Once` caller transfers its affine ticket, observes repeated exhaustion and prints one cleanup line per route. The document caller retains two fresh views through cursor cleanup and reuses the original buffer after they end. Inline and concrete-call controls remain. An immediate `None` leaves the actual ticket in its cursor, and that cursor's later destructor still blocks an early backing write. B002 also rejects writes while the yielded ticket, either document row or its observer remains live. A checked explicit return selects a permuted type/origin override over a same-named trait method. Checker-only controls reject a receiver-slot borrow passed off as the independent item (B003), discarding an opaque step result, and a function value of that relay (T010). The borrowed relay also admits whole-result local moves, independent branches, and an idle `?` exit. Checker-only controls reject propagation and overwrite that would discard an already stepped result, exposure of the receiver, and forwarding whose argument exits before activation. No generic owned `peel`, repeated steps or loop joins. |
| Joint result and continuing cursor controls | owned List (`tests/fixtures/traits/joint_step/owned_main.vro`), split slice (`tests/fixtures/traits/joint_step/split_main.vro`), nonterminal `None` (`tests/fixtures/traits/joint_step/pause.vro`); tests/semantics/traits.rs | Known cursor types return the first item with the advanced cursor, then resume or dispose of the cursor without losing the item. Shared views may alias; disjoint mutable items remain usable together and each blocks early growth. An affine item still protects the counter used by its Drop hook. Through the existing one-step relay, a `None` can destroy a pending item and still allow a later yield; exiting after that `None` destroys the prior result and the remaining owner exactly once. These controls do not qualify `peel[I: Iterator]` or multiple bound calls in one generic body. |
| Nominal iterator conversion with associated equality | owning seed (`tests/fixtures/traits/once/conversion.vro`), document selection (`tests/fixtures/text/parsed_reload/conversion.vro`); tests/semantics/{traits,text}.rs; tests/inspect.rs | Explicit consuming conversion keeps the actual ticket or document origin. The yielded items still block early backing writes and survive cursor cleanup; the callers retain the exact cleanup trace and backing reuse. A forward witness through an alias substitutes both type and origin permutations. An unused implementation must meet the item equation, not just the trait name. Checker-only controls reject a different trait with the same name, a different type (T001), and the same physical type with another origin (B003). Inspection preserves the equality through a renamed re-export in text and JSON; the formatter preserves the syntax. |
| Nominal for loops | owning loop (`tests/fixtures/traits/once/for_loop.vro`), document loop (`tests/fixtures/text/parsed_reload/for_loop.vro`); tests/semantics/{traits,text}.rs | Once-only iterable evaluation, writable tuple binding, exhaustion, labeled break and continue across an inner cursor, and return of a borrowed row. A native control adds conflicting inherent methods and checks the exact item/cursor Drop order before and after formatting. The returned row retains the document loan through cursor cleanup; checker-only B002 moves replacement before the last row use. Refutable item patterns, value-bearing breaks and unrelated conversion traits reject. No blanket conversion or generic loop composition. |
| Mutable slice iteration | mutable rows (`tests/fixtures/traits/mutable_elements.vro`); tests/semantics/{traits,slice_lookup}.rs | The source cursor keeps only the unvisited suffix. Two disjoint mutable items survive ordinary bound steps and cursor cleanup; an early loop return also keeps its item live. Break and continue leave the original collection intact. B002 rejects indexed removal and growth before those loans end. The standard cursor matches the independent inherent cursor's borrowed rows, embedded exclusive descriptors, affine and zero-sized Drop, empty-never, and tuple cases. |
| Shared slice iteration | affine elements (`tests/fixtures/traits/shared_elements.vro`), [grayscale analyzer](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/pgm-inspect/README.md); tests/semantics/{traits,pgm}.rs | Both direct `list.view()` and `iter.elements(list.view())` yield shared references to affine elements without acquiring them. Empty and exhausted cursors return None. Returned elements still block List growth after cursor cleanup (checker-only B002), including via the checked `adapt` and `step` relays. Qualified and dot calls resolve an alias-reordered head without changing its item or origin. Overlapping aliases, specialized heads, unused binders, and foreign impls reject. The histogram walks a shared slice directly; image tests retain exact mode, ties, and separate typed rejections for invalid or truncated rasters. |
| Projected cursor step | shared helper (`tests/fixtures/conversion_relay.vro`); tests/semantics/{traits,text}.rs; tests/inspect.rs | Derived lexical trait requirement without an explicit binder, exact sibling equation, and native step with the owning item or the document row still live after cursor cleanup. Bare bound and wrong sibling controls reject the step; early backing modification rejects even when only Drop uses the item. |
| Standard consuming conversion relay | standard declarations (`std/iter.vro`), shared helper (`tests/fixtures/conversion_relay.vro`); tests/semantics/{traits,text}.rs | One program instantiates the same checked `IntoIterator` relay for the owning seed and document selection. Exact cleanup output and early-write B002 controls protect the actual moved item and retained origins. The nominal conversion remains a native control. Checker-only coverage rejects another receiver move, Copy-bound acquisition, an identical nonstandard trait and a function value (T010). No projected-bound step or loop syntax. |
| Generated text reuse | append-within fixture (`tests/fixtures/text/append_within.vro`); tests/semantics/text.rs; `byte_append_within_reserves_before_copying_entry_offsets` in src/runtime.rs | The native renderer escapes `é&` once and duplicates the selected output using `try_append_within`. Hosted `append_within` also runs with covered capacity. Bounds precede both ordered scalar boundary checks, including empty ranges; a retained range error does not block later append. Covered capacity also exercises combining bytes and NUL; a live builder view rejects at the exclusive call. The runtime allocator test verifies unchanged owner, pointer, length, capacity and bytes on growth refusal, successful retry, and no allocation for covered or empty ranges. Disposable macOS arm64 probes compare the inline and extracted call under a forced backing relocation and a one-shot refusal: retry preserves the prefix and duplicates without replaying the formatter. An independent temporary copy gives the same report; rerendering increments the formatter counter twice. This does not qualify the full text-records specimen. |
| Numeric literal suffixes | tests/semantics/integers.rs (`numeric_suffixes_select_types_before_context_and_lower_exact_values`), examples/byte-map/map.vro | Exact native fixed-width and size-typed literals, direct f32 rounding and negative zero, signed minimum with grouping, integer range patterns, and formatter stability. Reject incompatible contexts, out-of-range values, negative unsigned values, malformed suffixes and suffixed tuple selectors. CSV report exercises the suffixed u64 hash seed. |
| Result unwrap | tests/semantics/result_recovery.rs; examples/basics/sort.vro | Ordinary consuming method, generic forwarding and a concrete function pointer through an alias. Success moves the actual payload and retains its loans. Failure drops the selected error, then traps without unwinding caller owners. The stable sort still retains its partial permutation on the handled error and reports the same cleanup order on success. |
| Result error mapping | std/core.vro; tests/semantics/{result_recovery,function_values}.rs | Native receiver-before-callback preparation on both tags, no invocation on Ok, one invocation on the actual Err, fresh returned owner and once-only cleanup. Fixed-origin callback output retains its backing while the other arm remains independent. A moved mapped append outcome retains the collection's actual insertion or refusal state. User-defined saved-value/explicit-return relay behaves the same; extra arm effects and live-loan conflicts reject. A generic helper forwards an opaque Ok owner with its exclusive backing and once-only Drop; opaque Err input still rejects. Disposable pool detachment, saved-result, and `catch` variants agreed, including actual empty checkout after detachment. Records parser variants agreed with direct `catch` on success and under native allocation/refusal injection. Constructor pointer composition is qualified separately above; closures remain unqualified. |
| Opaque applied constructor pointers | tests/semantics/result_recovery.rs; document limit fixture (`tests/fixtures/result_recovery/opaque_callback.vro`) | The rigid generic document check maps a refusal with a contextual unary case or a qualified case saved through two immutable locals; each preserves the actual document, backing and exactly-once cleanup. Disposable controls match lexical recovery, imported forwarding, postfix propagation and a verified user-defined relay. The refused document retries without replaying its input; a live child still blocks acquisition, and an eventual Drop can publish a loan to surviving storage. A direct pointer call in a consuming match transfers the same opaque owner through a moved constructor binding; a pointer from another call does not gain this proof. A local `if` selecting between two known constructors (including one bound inside the branch) preserves the owner through both direct calls and `map_err`, while mixing a known constructor with an unknown pointer still rejects. Native `Some`, `Ok`, and `Err` pointer controls preserve selected owners. The `Some` control also checks cleanup when argument evaluation exits early and rejects a write to the still-borrowed backing. A rigid generic selector also forms distinct case pointers for an owner nested in records. A checked generic direct relay preserves loans at a concrete call; the native caller forwards success unchanged and handles two refusal tags. It runs the same borrowed payload through concrete `map_err` and a consuming match with direct relay; the projected Err does not conflict with its own cleanup holder. Two exact generic forwarding helpers delegate to `map_err`, including reordered named inputs and a saved result. Through them an alternate target of the same type destroys the input and returns a replacement; a helper with additional work after its delegated call rejects. An imported helper, a saved input, and an explicit consuming match give the same output. The delegated callback can publish a replacement reference even when its result owns nothing; a premature write to that backing rejects. Lexical construction, direct invocation, and a saved-result relay agree. Disposable native callbacks invoked through both the direct relay and the concrete `map_err` projection wrote a replacement reference through a descriptor slot, even when the result carried no owner. The backing's loan still blocked a write before the slot's next read. Checker negatives retain the live backing loan and reject a repeated descriptor result after application, a mutable/replaced case pointer, and an unrestricted or runtime-selected generic callback of the same type. This is not generic indirect invocation outside a verified relay. |
| Staged load errors | load error fixture (`tests/fixtures/result_recovery/load_error.vro`); tests/semantics/{result_recovery,function_values}.rs | A generic loader maps `.Read`, `.Limit`, and `.Document`. UTF-8 validation and decimal parsing use `TextBuilder.from_bytes` and `num.parse_int`. Read, UTF-8, and nested parse refusals return the original bytes for repair and retry; a nested limit refusal retries only validation on the already parsed document. Success and all recoveries drop the ticket once. Live-loan checks cover every refusal; unrestricted generic conversion and coexisting opaque owners in a nested case still reject. Native output matches a lexical `catch` control. This does not qualify closures. |
| Numerics | tests/semantics/integers.rs, tests/semantics/native_integers.rs, tests/semantics/floats.rs, tests/semantics/float_conversions.rs, tests/semantics/checking.rs; src/ir/integers.rs | Fixed/native type identity, int literal fallback after context, typed MIN/MAX, native portable match/declaration coverage without invented retry worlds or irrefutability warnings, signed/unsigned native printing, arithmetic policies and guarded traps, shifts, fixed/native/float exact and truncating conversions, rounding/NaN/subnormals/fusion. Native arithmetic currently qualifies hosted64 only; native32 remains a gap. |
| Runnable basics | tests/semantics/entry.rs; examples/basics | Builds the published hello, function/loop, function-pointer, generic shared-Slice search, list borrowing/transfer, borrowed-record, generic borrowed-record and handled-error files; compares stdout, stderr and exit status |
| Explicit lease release | [Runnable caller](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/resources/release.vro), [generic pool](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/resources/explicit_pool.vro), tests/semantics/resources_example.rs | Native checkout, mutation, explicit release and recheckout reuse the original exclusive backing. Generic `drop(value)` of a lease runs the actual item's hook once before recheckout and leaves the pool empty. Checker controls reject disposal with a live getter, mutation of backing still held by a pool, reuse of a consumed lease, and implicit discard of a must-use lease. |
| Runnable resource protocol | tests/semantics/resources_example.rs; examples/resources | The owned-buffer and shared-view callers run directly and through imported repeated calls. Ordinary forwarding precedes explicit release, both pools check out again, and a copied view survives the drain and pools. Checker controls retain refused and already-inserted owners on allocation refusal, prohibit a live getter across the drain, and reject backing growth during a copied view's lifetime. Explicit drains keep borrow-free and observing Shared payload hooks in the original pools until destruction, in reverse pool order. Checker controls preserve the pool-held and escaped-copy backing conflicts, cleanup-only observing retention, Shared loan publication, readonly mutation, and Shared aliasing of receiver metadata. The exclusive borrowed-buffer collection and migrated bounded buffer caller are qualified in separate rows. |
| Collection resource cleanup | tests/semantics/member_cleanup.rs; examples/resources/{line,batch}.vro; member partition/identity unit tests | Published concrete writer batch and imported repeated execution; `Line.new` pre-reserves the final LF and keeps the borrowed buffer reusable on refusal so idempotent delimiter `finish`/Drop stays allocation-free and restores backing reuse; nested lists, finite nominal instances, variant members, closed generic payloads and opaque whole owners; independent copied views and intended readonly/live-getter/retainer negatives; post-hook child cleanup and repeated temporary-backed disposal; outer counting guards compose with actual Line hooks without duplicate delimiters, and three hook layers destroy variant children swapped through ordinary replacement in their current field order; held views/backing still reject. Generic mixed members run both the known outer hook and the actual opaque payload hook. Exclusive borrowed-buffer lease recovery is qualified separately below; general opaque referent publication and lending remain unqualified. |
| Generic explicit lease drain | [Runnable drain](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/resources/explicit_list.vro), early exit helper (`tests/fixtures/member_cleanup/generic_lease_early_exit.vro`), tests/semantics/member_cleanup.rs | Native imported drain on empty input and two scalar pools. Early exit releases the actual tail and destroys the remaining opaque payload exactly once. One pool with an Exclusive borrowed payload can check out again; its backing stays borrowed until the payload's last use. Backing mutation and release with a live getter reject with B002. |
| Coupled recheckout after a generic drain | [Borrowed batch](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/resources/explicit_list.vro), reassigned payload (`tests/fixtures/member_cleanup/reassigned_lease_slots.vro`), occupied slots (`tests/fixtures/member_cleanup/occupied_lease_slots.vro`), tests/semantics/member_cleanup.rs | A local move preserves the known two-member inventory; both exact pools recheckout and mutate independent exclusive payloads after the generic drain. The same declared interface can instead fill only one pool with the former peer's item. Old optional contents can survive. B002 still rejects a write to a possible backing after recovering just one payload, and a write to an old backing still retained by a slot. Does not qualify larger or unknown inventories or publishing hooks. |
| Known List inventory after fallible append | [Borrowed batch](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/resources/explicit_list.vro), tests/semantics/{list_pop,member_cleanup,allocation}.rs | Two handled appends (one through a moved result) feed a local move and generic drain, followed by two independent exclusive checkouts. Popping after a saved success releases the actual tail without losing the prefix. An indexed write invalidates old order; selecting the old result cannot release the replacement loan. The existing later-append control still retains the new member across a saved refusal. Ordinary List forwarding remains outside this route. |
| Whole-owner List forwarding | [Exclusive borrowed-buffer caller](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/resources/borrowed_leases.vro), tests/semantics/resources_example.rs | Direct and repeated imported callers handle fallible append, forward one opaque owner, explicitly drain, and recheck both pools. An imported alternative forwards through an intermediate generic List and pop. A plain List-to-List signature gets no order proof, and neither a held getter nor the backing loan held by a reusable pool can be ignored. |
| Known List inventory after replacement | tests/semantics/list_pop.rs | Whole local assignment retires old contents and preserves the new order: popping and dropping the tail releases only its backing. B002 still rejects direct mutation of the remaining member's backing, and an indexed update to a moved list still prevents using old order to free a backing. |
| Exclusive borrowed-lease collections | tests/semantics/borrowed_lease_collections.rs; resident borrowed-buffer fixture (`tests/fixtures/borrowed_lease_collections/resident_borrowed_buffers.vro`); src/ir/incoming.rs and capability unit tests | Native two-pool borrowed-Bytes collection with closed generic List[T] -> void disposal of resident leases, post-cleanup checkout and backing reuse only after pools end; imported generic consuming helpers also dispose conditionally moved wrapped leases across payload swaps, empty input and repeated caller rounds; native whole-local replacement destroys any remaining old scalar before installing a lease from an independent third pool; empty-member worlds preserve unmoved scalar loans and reject early checkout at the intended B002 spans; imported concrete/generic repeated forwarding, public getter payload swaps, reordered members, whole-list disposal inside a helper, and scalar-argument disposal before empty results; detached long children survive replacement with a ready spare, while reinstalling their suspended parent rejects. Resident backing, held getter and MAY outside-parent controls reject at the intended B002 spans. Rigid long-result eligibility and population-only closure remain separate from ordinary Exclusive identity and fresh-child authority. This is a bounded cleanup route, not partial opaque-list survival, general nested publication or OOM qualification. |
| Returning lender and nested resource cleanup | tests/semantics/borrowed_lease_lending.rs | Native outer checkout/result cleanup over a whole List of inner resident leases; imported generic Source filtering through an extracted owning filter helper, rejected-frame disposal, retry, exhaustion, subsequent checkout and backing reuse. The pool retains the payload throughout. A hooked whole-List payload prints its marker exactly once at final owner cleanup; empty whole payloads survive recheckout. Nested generic Carrier/Observe hooks preserve outer captures and survivor images. A checked valid prefix accompanies B002 negatives for held-frame receiver reuse, both backing pools and both still-live backing mutations. This is the bounded coupled route in the language reference, not arbitrary opaque publication or a compiler-cost/platform claim. |
| Records composition | tests/semantics/records.rs; examples/records | Independent grammar/query reference, offsets, empty/duplicate/missing values, generics/views, temporary key, recovery/reparse, staging friction, errors |
| Typed text formatting | [Page diagnostic](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/fixed-page/diagnostic.vro), tests/semantics/formatting.rs, refusing text sink (`tests/fixtures/traits/display_refusal.vro`) | One `Display` renders a saved diagnostic to stdout and owned text; default, zero and 255-digit minima, no truncation or uppercase. A partial refusal during padding keeps the accepted prefix and the actual sink error; the source request can be edited while the error is live, but the error's backing cannot. B003 rejects storing or returning the fresh request; an existing byte port remains usable on a trait with an additional text method. No formatting packs or generic `Write` adapter qualified. |
| I/O/entry/traps/install | tests/semantics/io.rs, tests/semantics/entry.rs, tests/semantics/traps.rs, tests/native.rs | Unix bytes, int limits/indexes, negative Argument/TooLarge results, detection-byte overflow before opening, bounded reads, broken output, entry reporting, library-root checking without main, native entry requirements, source traps without source files, failed tools, atomic output/source protection |

Numeric expectations use fixed-width reference arithmetic or independent mathematical
bounds. Floating conversion tables require the expected Result variant as well as
its value/error; an error cannot satisfy an expected-success case. Runtime operands
prevent reliance solely on constant folding. Floating checks
distinguish selected-format rounding from an unintended wider intermediate; NaN payload
portability is not promised.

Presence evidence distinguishes mutually exclusive variants from coexisting elements,
and known emptiness from unknown contents. Inactive roles create no descriptor/address/
permission. DATA/DERIVED publication, local authority checks, and producer-validated
result minima and conditional joint-frontier compatibility are distinct from
mere retention; private Q is not published.
See [V1 compiler architecture](compiler-semantics.md) for implementation rationale.

### Material gaps

The coverage catalog above owns qualified routes. These remaining boundaries do not
inherit qualification merely because a nearby finite case passes:

- Generic interfaces remain within the [implemented bounds](language.md#generic-functions).
  Generic trait-bound dispatch remains unqualified.
  The historical streaming-pipeline and iterator proposals, wider opaque
  interfaces, partial opaque-list survival, and general modular descriptor
  interfaces remain outside V1 qualification.
- General interface-only DATA beyond the finite normal-return contracts, full hidden
  descriptor effects, Element/coarse hidden writes, resource-bearing/recursive
  envelopes and repeated guards remain open. Source-less recursive cycles cannot
  bootstrap independently established facts; that does not prohibit well-typed
  divergence.
- Arbitrary destruction prefixes and general whole-value/canonical incidence already
  merged by a prior call remain unqualified. Finite source images and destination masks
  do not establish original-payload cohort identity, public Element identity, inverse
  access or readiness of every canonical MAY target. Cross-statement owner correlation
  and repeated-site precision remain restricted.
- Unknown owned payloads mixed with known Ex or stored in Ex referents, Shared member
  shells exposing Ex, general nested canonical publication and loan-relative recovery
  remain staged. Ambiguous/repeated receivers, general post-hook recovery and external
  state/factory behavior need their own evidence. Native non-retargeting fixtures use
  whole displaced descriptors, not longer-lived children exported from continuing slots.
- Physically enormous collections and arbitrary-stack safety are unqualified. The
  source-depth and alternative-work budgets cover the cataloged cases, not every
  compiler graph or arbitrary input.
- The standalone Rust runtime tests cover precise allocation-state invariants.
  Maintained native fixtures inject refusals in the List growth and Text copy
  and builder routes cataloged above. There is no general native
  refusal-injection harness. V1 did not qualify allocation elision, coallocation,
  or deferred materialization, including reservation coverage and stack-exhaustion
  behavior under those transformations. The native `list_bulk_copy` fixture covers the source
  implementation with scalar, zero-sized, and borrowed elements. The rest of the
  hosted/`try_*` migration and explicit resource completion remain unfinished.
  OS termination is not recoverable refusal.
- Ordinary printing errors may follow partial output or failed flush after
  complete output, without a retry offset. `ProgressWrite` is a separate route;
  it tracks acceptance, not delivery. The report's separate completion test
  covers a concrete in-memory buffer; host flush and scoped completion are
  not covered.
- Earlier Miri runs covered aligned growth, nested owner transfer, Copy slots,
  zero-sized callbacks, views and argument copies. The newer bounded-file Miri
  check below covers that runtime route only. These checks do not execute
  generated MLIR/reference code. Sanitizers and sustained fuzzing remain unqualified.

## Platform evidence

These are frozen committed-source checkpoints for V1. All required
debug/release, formatting, strict workspace/standalone Clippy,
and applicable CLI gates passed without skips at the named native checkpoints, including
supported generic templates/instances. Expanded query/composition cases at 6ce0209 passed
on macOS/Linux arm64. The subsequent native x86-64 run exercised the full suite
and both project workflows listed below.

| Route | Source checkpoint | Rust / LLVM | Evidence |
|---|---|---|---|
| Native Linux x86-64 | a674085 | Stable 1.100.1 / 23.1.7 | 1,438 locked tests per profile plus strict and CLI gates in Debian 13/Podman on Fedora 44; [checked element pairs and bike trips](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/route-query/README.md#move-a-bike-between-stops) |
| Native Linux x86-64 | e623580 | Stable 1.100.1 / 23.1.7 | 1,436 locked tests per profile plus strict and CLI gates in Debian 13/Podman on Fedora 44; [typed page diagnostic](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/fixed-page/diagnostic.vro) |
| Native Linux x86-64 | 38db97d | Stable 1.100.1 / 23.1.7 | 1,431 locked tests per profile and strict/CLI gates in Debian 13/Podman on Fedora 44; [last usable records export](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/text-records/README.md#report-from-the-last-usable-file) |
| Native Linux x86-64 | 32483df | Stable 1.100.1 / 23.1.7 | Required gates in Debian 13/Podman on Fedora 44; fixed-topology route query |
| Native Linux x86-64 | 33e2724 | Stable 1.100.1 / 23.1.7 | Required gates in Debian 13/Podman on Fedora 44; stdin refill and incremental P5 inspection |
| Native Linux x86-64 | 0a18f40 | Stable 1.100.1 / 23.1.7 | Required gates in Debian 13/Podman on Fedora 44; stalled and sticky report drains |
| Native Linux x86-64 | c77bbde | Stable 1.100.1 / 23.1.7 | Required gates in Debian 13/Podman on Fedora 44; explicit buffered report completion |
| Native Linux x86-64 | 5ab347d | Stable 1.100.1 / 23.1.7 | Required gates in Debian 13/Podman on Fedora 44; exact suffix retry on a continuing progress writer |
| Native Linux x86-64 | e211b7c | Stable 1.100.1 / 23.1.7 | Required gates in Debian 13/Podman on Fedora 44; hosted numeric report and staged `Write` refusal |
| Native Linux x86-64 | f3992bb | Stable 1.100.1 / 23.1.7 | Required gates in Debian 13/Podman on Fedora 44; continuing policy over validated UTF-8 rows |
| macOS arm64 | 39e6ef1 | Stable 1.100.1 / 23.1.6 | Required gates; named file read and the real bounded UTF-8 records CLI |
| macOS arm64, earlier matrix | 53bf5b5 | Stable 1.100.1 / 23.1.6 | Required gates, body-local projection, associated layout at witness formation, borrowed step flow, requirement-derived cursor calls, borrowed record entry traversal, byte-line iteration, fallible CSV row and writer refactors, borrowed cursor resumption, blanket cursor conversion through checked traits, shared sequence view helpers, records, CSV and grayscale CLIs, recursive mutable collection calls, ordered ByteMap traversal in the CSV and log reports, CSV summary dependency, named cursor forwarding, dependency export-root repair, formatting affine rows, borrowed row search, checked expression inspection, guarded nominal traits, derived record and enum `Debug`, borrowed byte presentation and generic formatting preserving writer refusals, owning List iteration in the resource drain, indentation cursor with a mutable callable bound, generic line range writer with associated error, writable scalar captures in a line cursor, shared callable bounds and typed refusal with fixed-page retry, closure snapshots and shared captures with fixed lexical binders, typed decimal output through generic `Write`, inline scalar arrays, named payloads, defaults, writable scalar bound calls, captureless callbacks in free functions and methods, direct nominal invocation, generic comparator errors in shared checks and mutable sort, list operations, explicit-slot pipes, inherited override signatures, and shared and mutable slice iteration |
| Linux arm64 | 53bf5b5 | Stable 1.100.1 / 23.1.7 | Required gates and the same CLI checks in Debian 13 on OrbStack |
| Native Linux x86-64 | 53bf5b5 | Stable 1.100.1 / 23.1.7 | Required gates and the same CLI checks in Debian 13/Podman on Fedora 44 x86-64 |
| Translated Linux x86-64 | Historical backend subset | 1.91 and baseline toolchain | Partial execution; workspace fails missing-runtime-compiler assertion |

At `a674085`, native Linux x86-64 passed 1,438 locked workspace tests per
profile, strict workspace/runtime formatting and Clippy, and both profiles of
the records, pipe-cleanup, and route-query CLI checks. The trip program and
both declared route project tests passed. Follow-up `95e951b` adds checks for
both invalid-index positions and intermediate dock states; the 13 slice
splitting tests and the route project passed in both Linux profiles on that
source. The initial focused slice suite, final route CLI, and Rust stop-pair
control passed on macOS arm64 with Rust 1.100.1 (LLVM 23.1.6 for Vero).
No full macOS or Linux arm64 suite or Miri was run for this change.

At `e623580` (tree `45a707db1ff312af02ead47c1cb83531aef9070a`), native
Linux x86-64 passed 1,436 locked workspace tests per profile, strict
workspace/runtime formatting and Clippy, and both profiles of the records,
pipe cleanup, and fixed-page diagnostic CLI checks. A closed stdout pipe
returned exit 1 and `IoError.Write` from the real diagnostic in both profiles.
The focused formatting suite and CLI checks passed on macOS arm64 with
LLVM 23.1.6; the full macOS qualification was stopped after Linux passed.
No Miri or Linux arm64 qualification was run for this change.

At `32483df`, native Linux x86-64 passed 1,430 locked workspace tests per
profile, strict workspace/runtime formatting and Clippy, and both profiles of
the records and route-query CLI checks. The declared route test keeps its first
path after the input ends, a second search runs, and the graph is replaced.
The focused CLI and project test passed on macOS arm64. An independent
exhaustive simple-path oracle matched 1,080 native CLI queries on 30 six-stop
networks, including exact tie-breaking and unreachable status. No compiler,
standard library, or runtime code changed. Full macOS and Linux arm64 suites
and Miri were not rerun.

At `33e2724`, native Linux x86-64 passed 1,429 locked workspace tests per
profile, strict workspace/runtime formatting and Clippy, and both profiles of
the records, report, and PGM CLI checks. The stream inspector matches the
whole-file report for supported inputs, rejects bytes in the next read after
image completion, and distinguishes actual EOF from a read error. Direct
and extracted byte-view calls reject refills that would overwrite live views.
The same focused PGM, borrowing, and runtime tests passed on macOS arm64.
A focused Miri run on nightly `75a3786af` checked the runtime read loop with a
scripted reader, not generated code or live stdin. Full macOS and Linux arm64
suites were not rerun.

At `0a18f40`, native Linux x86-64 passed 1,427 locked workspace tests per
profile, strict workspace/runtime formatting and Clippy, and both profiles of
the records and report CLI gates. The delivery target resumes a stalled drain
at byte 3, returns the latched error without another downstream attempt on
sticky failure, and drops a fully accepted report without flushing it. The
text-records project and hosted CLI also passed on macOS arm64. Disposable
mutations that lost the stall offset or reread the current error token trapped
as intended. No compiler or runtime changed. There was no full macOS,
Linux arm64, Miri, or host-file completion run.

At `c77bbde`, native Linux x86-64 passed 1,427 locked workspace tests per
profile, strict workspace/runtime formatting and Clippy, and both profiles
of the records and report CLI gates. The real delivery target distinguishes
report acceptance from downstream completion and resumes the drain without
replaying the report. It also abandons a partially drained writer without
another downstream offer. All three text-records targets and the hosted CLI
passed on macOS arm64; a disposable mutation of the abandonment check trapped
at destruction, confirming the hook ran. No compiler or runtime changed.
There was no full macOS, Linux arm64, Miri, or host-file completion run.

At `5ab347d`, native Linux x86-64 passed 1,427 locked workspace tests per
profile, strict workspace/runtime formatting and Clippy, and the records and
hosted report CLI gates in both profiles. The delivery target resumes after
partial refusal and makes no repeat offer after full acceptance with error.
The additional trap and checker tests reject invalid counts, request retention,
and unrelated writes through the opaque progress port, while keeping the
actual error backing live. The focused delivery, trap, and checker tests also
passed on macOS arm64. The runtime was unchanged; Miri, Linux arm64 and the
full macOS suites were not rerun. Explicit completion was not tested.

At `e211b7c`, native Linux x86-64 passed 1,425 locked workspace tests per
profile, strict workspace/runtime formatting and Clippy, and both profiles of the
records and hosted report CLI checks. The hosted report writes exact totals
or returns before output on document or summary failure. A `Write`-only sink
accepts a partial prefix and returns its actual error in either output stage;
no later write runs. The checker rejects early mutation of the error's live
backing through a generic record wrapper. The two focused native report tests
also passed on macOS arm64; the full macOS suites were not rerun. This route
does not qualify general `print_to` or progress and completion APIs. Runtime
source did not change; Miri and Linux arm64 were not rerun.

At `f3992bb`, native Linux x86-64 passed 1,423 locked workspace tests per
profile, strict formatting and Clippy (workspace and standalone runtime),
and the records CLI and declared test targets in both profiles. The
[batch target](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/text-records/tests/batches/main.vro) verifies that a
sum overflow preserves the previous count and sum, spends the policy slot for
the failing row, and stops later visits without changing the independent audit
plan. A separate callable relay control keeps the actual receiver backings live
without retaining the unrelated request view. The macOS 26.7.3 arm64 debug run
passed the native suite and both project workflows; this is not a new full
macOS checkpoint. Runtime source did not change; Miri was not rerun. Linux
arm64 was not rerun.

At `39e6ef1`, macOS 26.7.3 arm64 passed 1,420 locked workspace tests per
profile, strict workspace/runtime formatting and Clippy, and the records
listing, lookup and project test gates. The named std read reuses the checked
file operation, adding typed invalid-path rejection and a real UTF-8 document
entry. Its CLI tests cover empty, exact-limit and oversized files, validation
before any output, all I/O status variants across the new and existing routes, and
actual closed stdout. A focused Miri run of the standalone runtime's bounded-file
check passed on nightly `75a3786af` with filesystem access enabled. Linux was
not rerun at this checkpoint; no new Linux or full report qualification follows.

At `53bf5b5`, macOS arm64 and native Debian 13 Linux arm64 and x86-64 each
passed 1,417 locked workspace tests per profile and the strict workspace,
runtime, documentation, and CLI gates. The imported native fixture uses
body-only associated types through generic forwarding, an inferred function
pointer, nested closure bodies, and a sibling cursor equality. Inspection
shows no new public binder. Unsized phantom arguments work; storage without
a Sized proof rejects during checking. The regression control covers both
a retained erased argument in a recursive pointer application and an
associated type used only in a pointer's invocation domain. Generic cursor
loops and generic owned `peel` remain unsupported. Runtime source did not
change; Miri was not rerun.

At `1facf66`, macOS arm64 and native Debian 13 Linux arm64 and x86-64 each
passed 1,415 locked workspace tests per profile and the strict workspace,
runtime, documentation, and CLI gates. A generic phantom cursor cannot publish
an `Iterator` item without a Sized proof, even if no code calls `next`. The
CLI also exercises an owning cursor through blanket conversion and accepts
an unsized member used only by reference or in a callback domain. The blanket
requires Sized on its subject to return that subject by value. Runtime source
did not change; Miri was not rerun.

At `91a0036`, macOS arm64 and native Debian 13 Linux arm64 and x86-64 each
passed 1,411 locked workspace tests per profile and the strict workspace,
runtime, documentation, and CLI gates. A borrowed bound step can move its
whole result through locals and branches, or return early without stepping.
The native control (`tests/fixtures/traits/joint_step/pause.vro`) checks both
conditional paths and propagation before a step. Skipping the step leaves the
cursor untouched; an invoked `None` can destroy one item and still allow a
later yield. Propagation that would discard an already stepped result and
forwarding cancelled during argument preparation both reject without invoking
native tools. Generic owned `peel`, `take_two`, and generic loops remain
unsupported. Runtime source did not change; Miri was not rerun.

At `6eb20cf`, macOS arm64 and native Debian 13 Linux arm64 and x86-64 each
passed 1,410 locked workspace tests per profile and the strict workspace,
runtime, documentation, and CLI gates. Bound relays now prepare invocations
from the applied trait requirement. Projected steps and reference forwarding
still use the same public effects. The joint step controls return the actual
head and continuing cursor through a bound `pull` with a known cursor head;
subsequent yields, destructor order, and early-write rejections are unchanged.
Generic `peel` and `take_two` remain unsupported. Runtime source did not change;
Miri was not rerun.

At `45a99d9`, macOS arm64 and native Debian 13 Linux arm64 and x86-64 each
passed 1,407 locked workspace tests per profile and the strict workspace,
runtime, documentation, and CLI gates. The records list and `Index.find` share
`Index.entries()`. The [public API test](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/records/tests/parser/main.vro)
breaks from a borrowed loop, resumes the same cursor, and reads all three
entries after it ends. A retained entry still prevents `Index.into_bytes()`;
recovery succeeds after the last use. Before and after the refactor, listing
kept duplicate keys in input order, lookup returned the first match, and eight
CLI cases matched exact stdout, stderr, and exit status. Runtime source did
not change; Miri was not rerun.

At `26b91f4`, macOS arm64 and native Debian 13 Linux arm64 and x86-64 each
passed 1,407 locked workspace tests per profile and the strict workspace,
runtime, documentation, and CLI gates. `std.bytes.Lines` uses the ordinary
`Iterator` trait. The native test interleaves borrowed loops and `next()`,
retains the first and last lines after the cursor ends, and permits backing
growth only after their last use. Line views still include CR when present.
The [log parser](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/log-summary/levels/lib.vro) uses a consuming loop.
Its first-seen counts, blank-line diagnostics, and handling of an unterminated
last record match the manual loop, including exact stdout, stderr, and exit
status. Runtime source did not change; Miri was not rerun.

At `09ae9ad`, macOS arm64 and native Debian 13 Linux arm64 and x86-64 each
passed 1,407 locked workspace tests per profile and the strict workspace,
runtime, documentation, and CLI gates. In the
[CSV summary test](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/csv-report/summary/report.test.vro), a bad
number leaves the accepted totals and the cursor at the next record. A
syntax error leaves the cursor at the failing field. The
[output test](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/csv-report/tests/output/main.test.vro) refuses
after a partial row and continues with only the next group on a different
sink. The refusal remains readable after sink and cursor cleanup. Mutating
the backing of either retained CSV view or the writer refusal before its
last use rejects with B002. The public summary interface and exact CLI
output and statuses stay unchanged; the CLI does not retry. Runtime source
did not change; Miri was not rerun.

At `1459232`, macOS arm64 and native Debian 13 Linux arm64 and x86-64 each
passed 1,407 locked workspace tests per profile and the strict workspace,
runtime, documentation, and CLI gates. Breaking from `for item in mut cursor`
leaves the original cursor at its next item. The affine List test matches the
manual loop's item and destructor trace, `1\n101\n2\n102\n3\n103\n`. The
document cursor (`tests/fixtures/text/parsed_reload/resume_cursor.vro`)
retains two rows after cursor cleanup and prints `oakelmyew`; early backing
replacement for either row rejects with B002. Two mutable slice items remain
usable after their cursor ends, but growing the backing list before their
last use rejects with B002. ByteMap's declared tests break after the first
entry and read the second from the same cursor. The slice-backed and
sibling-witness variants still preserve the inspected `items` signature,
declared tests, and exact CSV and log output from an unrelated directory.
Runtime source did not change; Miri was not rerun.

At `f77a36a`, macOS arm64 and native Debian 13 Linux arm64 and x86-64 each
passed 1,402 locked workspace tests per profile and the strict workspace,
runtime, documentation, and CLI gates. The standard blanket `IntoIterator`
implementation preserves affine cursor items and cleanup (`11\n111\n22\n122\n133\n`)
and keeps two document-backed rows usable after cursor cleanup (`oakelm`).
Early writes to either row's backing reject with B002. An unused handwritten
implementation on a matching cursor head rejects with T001 in either
declaration order. `ByteMap.Items` no longer needs an identity adapter.
Moving its `Iterator` implementation to a sibling file preserves the public
`items` signature, declared map and CSV tests, and exact CSV and log report
output from an unrelated working directory. Runtime source did not change;
Miri was not rerun.

At `b25a83b`, macOS arm64 and native Debian 13 Linux arm64 and x86-64 each
passed 1,394 locked workspace tests per profile and the strict workspace,
runtime, documentation, and CLI gates. A named shared slice helper leaves
borrowed keys usable with an unrelated writer after both lists end (exact
`bc`). Early writes to either eligible sequence or the actual key backing
reject with B002. Mixed List/Array and optional sequence tests retain all
possible sources. Read-only slots too short to lend do not block independent
writes, while a copied shared descriptor still protects its referent. In a
disposable copy of ByteMap, changing `Items` to hold a slice leaves the
inspected `items` signature, declared tests, and exact CSV and log report
outputs unchanged from an unrelated working directory. Runtime source did
not change; Miri was not rerun.

At `b935012`, macOS arm64 and native Debian 13 Linux arm64 and x86-64 each
passed 1,390 locked workspace tests per profile and the strict workspace,
runtime, documentation, and CLI gates. Generic three-way quicksort preserves
the original affine rows and prints `1\n1\n1\n2\n2\n3\n3\n`. Mutual
recursion pops and drops two rows before propagating a refusal; it keeps the
remaining row and its backing, with trace `66\n67\n1\n65\n`. Reversal
preserves exclusive targets through cleanup, `44\n33\n22\n11\n`. Early
backing mutation still rejects with B002; a cyclic opaque result still rejects
with T010. Moving the partition helper to a sibling file in a named library
preserves inspection JSON, declared tests, and exact native output from an
unrelated working directory. Runtime source did not change; Miri was not rerun.

At `61cc417`, macOS arm64 and native Debian 13 Linux arm64 and x86-64 each
passed 1,385 locked workspace tests per profile and the strict workspace,
runtime, documentation, and CLI gates. The CSV and log reports retain their
exact output with [`ByteMap.items()`](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/byte-map/map.vro). The map
tests cover empty traversal, insertion order after replacement, and retained
keys and affine value references. Early writes to the key backing or the map
while its value reference is live reject with B002. On macOS, moving the cursor
and its method to a sibling file preserved the inspected interface, the
declared tests, and both native reports from an unrelated working directory.
Runtime source did not change; Miri was not rerun.

At `4f1ad4e`, macOS arm64 and native Debian 13 Linux arm64 and x86-64 each
passed 1,385 locked workspace tests per profile and the strict workspace,
runtime, documentation, and CLI gates. The [CSV summary library](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/csv-report/summary/report.vro)
checks as a named dependency, and its consumer tests exercise counts, sums,
typed width and number errors, and key views retained after map cleanup. The
column-name buffer can change while the map is still live; early mutation of
the CSV buffer while a returned key is live rejects with B002. The CLI keeps
the same exact count, sum and refusal outputs and statuses from an unrelated
working directory. Runtime source did not change; Miri was not rerun.

At `8946b2e`, macOS arm64 and native Debian 13 Linux arm64 and x86-64 each
passed 1,385 locked workspace tests per profile and the strict workspace,
runtime, documentation, and CLI gates. The named cursor relays preserve the
owning trace `release: Owner\nrelease: Owner\n` and let a borrowed document
cursor retain two rows after it ends. A forwarded idle helper does not advance
the cursor. Early backing mutation rejects with B002; a redirected receiver or
multiple steps reject with T010. A macOS named-dependency refactor moved the
relay bodies into a private helper file; inspected public signatures, consumer
tests, and native output from an unrelated directory stayed unchanged. Runtime
source did not change; Miri was not rerun.

At `aae464e`, macOS arm64 and native Debian 13 Linux arm64 and x86-64 each
passed 1,384 locked workspace tests per profile and the strict workspace,
runtime, documentation, and CLI gates. A library with an entry below an empty
export root checks by itself; both module and member imports report N004 at the
import and explain why changing only `entry` will not fix it. Setting the export
root to the library's source directory produces exactly `42\n` from an unrelated
working directory. Runtime source did not change; Miri was not rerun.

At `f2c0795`, macOS arm64 and native Debian 13 Linux arm64 and x86-64 each
passed 1,383 locked workspace tests per profile and the strict workspace,
runtime, documentation, and CLI gates. The affine row fixture (`tests/fixtures/traits/generic_debug_affine_row.vro`)
keeps its owned buffer after writer refusal and uses the borrowed label once in
`Drop`. The label backing can grow after that destructor while the independent
writer error is still live. Early growth of the label backing or either
candidate writer backing rejects with B002. Runtime source did not change;
Miri was not rerun.

At `3c38f90`, macOS arm64 and native Debian 13 Linux arm64 and x86-64 each
passed 1,382 locked workspace tests per profile, workspace and standalone
runtime formatting and strict Clippy, and the full CLI checks. Routing the
borrowed report through a generic free helper preserves the exact output and
writer refusal. Adding a second helper with reordered type parameters does not
change which row and writer loans prevent early growth. Explicitly coupling
the shared input and writer origins remains outside this route. In the macOS
authoring check, a named local dependency added a private forwarding helper
without changing its inspected public signature, refusal test, or application
output. Runtime source did not change; Miri was not rerun.

At `46b7bd2`, macOS arm64 and native Debian 13 Linux arm64 and x86-64 each
passed 1,381 locked workspace tests per profile, workspace and standalone runtime
formatting and strict Clippy, and the full CLI checks. The
borrowed report (`tests/fixtures/traits/generic_debug_borrowed_report.vro`)
stops on its fourth write, leaves both rows available, and prints
`3\n4\nL!\nA\nAaBb` without a trailing newline. The row's own backing
can grow after its last row use, before the refusal's last use. If the writer
also borrows that backing, early growth still rejects with B002. So does early
growth of either possible independent writer backing. A report containing an
exclusive reference remains outside this route. Runtime source did not change;
Miri was not rerun.

At `07f19c4`, macOS arm64 and native Debian 13 Linux arm64 and x86-64 each
passed 1,380 locked workspace tests per profile, workspace and standalone runtime
formatting and strict Clippy, and the full CLI checks. The
[generic list formatter](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/basics/debug_list.vro) prints `[7, 8]`
followed by a newline. On refusal from a custom writer, the same formatter
stops on the fourth write, leaves both affine rows available for extraction,
and retains either possible writer backing without borrowing those rows. In
a macOS authoring check, an application imported the formatter from a named
local dependency. Switching from a `for` loop to an indexed loop preserved
the inspected report type, the dependency's refusal test, and exact output.
Runtime source did not change; Miri was not rerun.

At `efd2647`, macOS arm64 and native Debian 13 Linux arm64 and x86-64 each
passed 1,378 locked workspace tests per profile, workspace and standalone runtime
formatting and strict Clippy, and the full CLI checks. The
[row search](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/basics/find_row.vro) uses one generic helper with a
borrowing closure, a function pointer, and a named callable. It prints
`B7`, `A2`, `B7`, then `ABCBQ` without a trailing newline. The returned row
still prevents changing its list, but not reusing the independent query backing
once the predicate is no longer used. An earlier query write rejects with B002.
Explicit pointer type arguments no longer panic during proof of a shared bound.
The macOS authoring check extracted a named local dependency and replaced its
indexed loop with a `for` over the same slice, preserving the inspected signature
and exact output. Runtime source did not change; Miri was not rerun.

At `dca9c9c`, macOS arm64 and native Debian 13 Linux arm64 and x86-64 each
passed 1,375 locked workspace tests per profile, workspace and standalone runtime
formatting and strict Clippy, and the full CLI checks. In an unrelated directory
with native tools unavailable, `vero inspect --at` reported the records parser's
selected helper and a guarded trait call's shared argument. The inspection tests
distinguish written evaluation order from labeled delivery, show an exiting
call's prefix without a selected invocation, and reject queries into imported
bodies. This supersedes the earlier x86-64 checkpoint; the intervening results
below describe the platforms actually run at each source revision. Runtime source
did not change; Miri was not rerun.

At `c6285e1`, both arm64 routes passed 1,372 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the full CLI
checks. The [measurement wrapper](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/basics/conditional_measure.vro)
printed `9`, `9`, `5`, `5` through nested, forwarded and indirect calls. A
matching head with no field witness rejects at direct calls, generic calls,
applied function values and associated bounds. A macOS authoring check moved
the two implementations into a sibling file in a named local dependency and
reversed their order; library and app checks, the inspected `report` contract
and the native output were unchanged. The runtime did not change; Miri was not
rerun.

At `dc92f51`, both arm64 routes passed 1,369 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the full CLI
checks. The generic Debug fixture (`tests/fixtures/traits/derived_phantom_debug.vro`)
adds an unused type parameter to the types in a diagnostic. Its marker does not
implement `Debug`, and the refactor prints the same bytes as the closed types.
A stored field of unknown type still rejects at the written field type. The
runtime did not change; Miri was not rerun.

At `9e8efd7`, both arm64 routes passed 1,368 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the full
CLI checks. The [named diagnostic](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/basics/derived_diagnostic.vro)
printed `RowError.WrongWidth { row: 4, expected: 3, found: 2 }` in declaration
order, matching a handwritten formatter. The tests move an affine field out
of the error after formatting and observe one drop. Missing field `Debug`
points to the field, and writer refusal keeps both possible error backings
without writing the suffix. A macOS check moved the records parser's `parse`
function to a new file inside its named local dependency. From an unrelated
directory, library and application tests, inspected `parse` and `Index`, and
list, lookup, and malformed-input behavior were unchanged. The private key
helper stayed inaccessible to the caller. The runtime did not change; Miri
was not rerun.

At `68de077`, both arm64 routes passed 1,366 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the full CLI
checks. The [typed error example](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/basics/derived_error.vro) printed
`7`, `DigitError.Empty`, and `DigitError.Invalid(65)` on separate lines.
Missing payload `Debug` points to the written type. An affine active payload
survives formatting and is dropped once later. The refusal cases stop at the
active payload: the borrowed error protects either writer backing, while the
owned error fixture (`tests/fixtures/traits/derived_owned_refusal.vro`)
recovers and edits the bytes transferred out of the writer. The runtime did not
change; Miri was not rerun.

At `c7ce4d5`, both arm64 routes passed 1,363 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the full CLI
checks. The [derived formatter](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/basics/derived_debug.vro) prints nested
records in field order, including private fields. A missing field implementation
points to the written field; a competing manual implementation is rejected.
The refusal test keeps the actual writer error and stops before the suffix.
A macOS authoring check replaced a named local library's handwritten formatters
with derives and moved a private type into another file. The caller's output,
the inspected constructor, and the declared test's result were unchanged;
external field access still failed. The runtime did not change; Miri was not
rerun.

At `d205d82`, both arm64 routes passed 1,359 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the full
CLI checks. The [byte presentation example](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/basics/debug_bytes.vro)
printed the escaped literal and then reused the backing buffer. Moving the
append before the adapter's last use rejected with B002. The formatter tests
cover empty input, private representation, independent view and writer
origins, and refusal while closing a literal. Both possible writer backings
remain protected by the error, whether the writer already retains the view
or the request comes from a separate buffer. The runtime did not change;
Miri was not rerun.

At `86785b9`, both arm64 routes passed 1,356 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the full
CLI checks. The [summary helper](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/basics/debug_summary.vro) also
printed `[ 42 ]` and `[ true ]`. The scalar CLI fixture (`tests/fixtures/traits/scalar_debug.vro`)
printed both booleans and the signed minima and unsigned maxima across all
integer widths, including `int` and `uint`. The tests distinguish `int` from
`i64`, reject a second implementation through an alias, and reject a scalar
implementation outside the trait's module. The scalar refusal test preserved the
writer's actual error and either possible backing, with one attempted write and
no retry or suffix. The runtime did not change; Miri was not rerun. The native
Linux x86-64 checkpoint remains `da3c98d`.

At `683478d`, both arm64 routes passed 1,353 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the CLI
checks above. The [summary helper](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/basics/debug_summary.vro) printed
`[ level=13 ]` and `[ revision=7 ]` on separate lines. The
generic method tests (`tests/semantics/generic_trait_methods.rs`) cover an
applied function pointer, cancellation before invocation, and a reordered
relay that retains the actual writer refusal. Early growth of either possible
refusal backing rejects with B002. Passing a loan-bearing shared value through
this bounded route rejects with T010, including at function-pointer formation.
On macOS, extracting the helper's body into another file in a named local
library and reordering its private binders preserved inspection JSON, declared
tests and caller output. The runtime did not change; Miri was not rerun. The
native Linux x86-64 checkpoint remains `da3c98d`.

At `c0a7cd8`, both arm64 routes passed 1,350 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the CLI checks
above. The [manual formatter](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/basics/debug_row.vro) prints
`Row { code: 13, bytes: 1 }` and a newline. CLI inspection exposes the method-local
writer bound and the exact `W.Error` result. The
generic method tests (`tests/semantics/generic_trait_methods.rs`) also exercise
qualified calls, distinct implementation and method binders, and a refusal on
the fourth write. Either candidate backing rejects early growth with B002, but
the formatted value remains independently mutable. Moving the formatter into a
separate file in a named local library preserved inspection JSON, declared tests,
and native output from an unrelated working directory on macOS. This does not
cover calls through an opaque `T: Debug` bound. The runtime did not change; Miri
was not rerun. Native Linux x86-64 was not rerun.

At `84bc4f5`, both arm64 routes passed 1,347 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the CLI checks
above. The [resource drain](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/resources/explicit_pool.vro) consumes a
list of leases through `for` in insertion order. The explicit-release program
exits silently; the lease program still prints `A\nA\nB\n`. The
iteration tests (`tests/semantics/owned_list_iteration.rs`) check cleanup on
`continue`, `break`, and returning an item as a typed refusal. A generic step
returns an actual owner whose backing loan survives the cursor; growing that
backing early rejects with B002. The conversion and each step reuse the
original backing allocation. Nine standalone list runtime tests, including
aligned owners, allocation refusal and compaction, and logical zero-sized
transfer, passed Miri on macOS arm64 (`6c709eb428`, 2026-11-25). This was not a
Miri run of generated code. Native Linux x86-64 was not rerun; its full
checkpoint remains `da3c98d`.

At `049bdd1`, both arm64 routes passed 1,345 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the CLI checks
above. The [indentation cursor](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/basics/indentation.vro) advances the
same closure across calls to a generic helper with an inspected `F: mut fn()`
bound. Five spaces print `2\n3\n`; empty input and one space print `0\n0\n`
and `1\n0\n`. Early growth of the input rejects with B002; growth after the
cursor's last call leaves output unchanged. The
callable tests (`tests/semantics/mutable_callable_bounds.rs`) cover nominal,
closure, and function-pointer arguments, cancellation before invocation, and
both possible retained backings after permutation through the writable receiver.
The supported inputs and effects remain [bounded](language.md#mutable-callable-bounds).
Native Linux x86-64 was not rerun; its full checkpoint remains `da3c98d`.
Runtime source did not change; Miri was not rerun.

At `f19297a`, both arm64 routes passed 1,342 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the CLI checks
above. The [range writer](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/basics/line_ranges.vro) uses a private
cursor inside a generic `Write` helper whose inspected return type is
`Result[void, W.Error]`. It preserves the line cursor's exact output, and the
caller can grow the input after the call. The refusing sink test (`tests/semantics/projected_write.rs`)
accepts four writes, refuses the fifth, and retains a view of the sink's
backing. Either backing rejects early growth with B002 while the refusal is live;
the input can already grow. A literal still cannot introduce a new projection
of the enclosing type binder. A captureless literal created in a function with
an associated parameter also executes as a function pointer after the call.
Native Linux x86-64 was not rerun; its full checkpoint remains `da3c98d`.
Runtime source did not change; Miri was not rerun.

At `3ae45f4`, both arm64 routes passed 1,339 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the CLI checks
above. The [line cursor](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/basics/line_cursor.vro) keeps its own position
and an input loan across calls. It reports `0:3\n4:0\n5:2\n` for a file with an
empty line and an unterminated two-byte final line. It accepts an empty file and
adds no extra record after a trailing newline. Growing the backing before the
cursor's last use rejects with B002; growing it after that use preserves the
output. The capture tests (`tests/semantics/capture_exclusive.rs`) exercise
independent copies of owned state, forwarding an exclusively borrowed capture
through a generic list, and interruption of construction and invocation. An
exclusive receiver does not let a callback write through a read-only capture.
Native Linux x86-64 was not rerun; its full checkpoint remains `da3c98d`.
Runtime source did not change; Miri was not rerun.

At `4bc443e`, both arm64 routes passed 1,335 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the CLI checks
above. The [page scan](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/fixed-page/main.vro) preserves the predicate's
typed refusal and reports offset 6. The caller retries from that offset without
rescanning earlier pages. A closure, nominal callable, and function pointer use
one fallible helper (`tests/fixtures/function_values/fallible_shared.vro`). Its
trace `66\n33\n33\n99\n33\n33\n99\n66\n66\n` shows that a refusal skips later
calls, returns the owned buffer intact, and runs its destructor once. Disposing
of the buffer while a view is live rejects with B002; opaque and loan-bearing
errors are outside this route. Native Linux x86-64 passed workspace and runtime
formatting and Clippy, the 1,335 debug tests, and debug CLI checks. The host
disconnected during release, so its complete checkpoint remains `da3c98d`.
Runtime source did not change; Miri was not rerun.

At `da3c98d`, all three routes passed 1,332 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the CLI checks
above. The [fixed-page traversal](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/fixed-page/main.vro) uses a shared
callable bound. A shared capture, snapshot, or equivalent nominal callable
preserves the same first match and late failure offsets. The
imported callback test (`tests/semantics/shared_callable_bounds.rs`) also uses
a function pointer. It prints `67\n66\n`: the threshold can change while the
returned view still reads the original image. Writing the threshold before the
call or the image before the view's last use rejects with B002. A fixed input
origin cannot satisfy the fresh bound (T001). An argument that returns early
exits 7 with `1\n2\n` and does not invoke the callback. Runtime source did not
change; Miri was not rerun.

At `f275062`, all three routes passed 1,327 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the CLI checks
above. The page predicate checks against the image's fixed origin; shared,
snapshot, and equivalent nominal predicates give the same result and offsets.
A closure taking a shorter local view for a fixed enclosing origin rejects with
B003 even if it ignores that input. A view relayed from a written input stays
valid after the callback ends (`66\n67\n`). Fixed enclosing types, including a
type used only in the callback body, retain the actual borrowed ticket
(`42\nAAB`); early growth is B002. Runtime source did not change; Miri was not rerun.

At `f1a70c4`, all three routes passed 1,325 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the CLI checks
above. The page search exits silently with the same result and failure offsets
using a shared capture, a scalar snapshot, or a nominal callable. An early image
write rejects with B002. Mixed place and byte-view captures survive copying the
environment and print `75\n75\n9\nAB`; early writes through either original owner
reject. A descriptor snapshot still reads the original target after the source
slot is rebound (`7\n11\n19\n`). Borrowing an affine owner neither moves nor
prematurely destroys it (`8\n9\n99\n`). A capture cannot escape its backing
scope. Runtime source did not change; Miri was not rerun.

At `cad55e7`, all three routes passed 1,321 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the CLI checks
above. The [page search](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/fixed-page/main.vro) and its nominal callable
refactor exit silently with the same first match and late failure offsets.
Changing the matching page before the last payload use rejects with B002.
Snapshot initializers and array-copy independence give `12\n180\n190\n180\n`;
construction and invocation interruption exit 7 with `1\n2\n` and `4\n5\n`,
respectively. A view from a written input survives callback scope, but a borrow
of the hidden environment cannot escape via that input's origin. Runtime source
did not change; Miri was not rerun.

At `8d05e89`, all three routes passed 1,315 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the CLI checks
above. The decimal sink fixture (`tests/fixtures/traits/projected_write/decimal.vro`)
prints `1\n2\nXYZ\nA\nAaBb`: one accepted write, one refusal, and the real borrowed
sink error retained after the formatter and sink exit. Early growth of either
candidate backing is B002. Exact decimal tests cover the signed extrema,
unsigned maximum, and zero. The generic CSV diagnostic and its concrete `Stderr`
refactor produce identical output and statuses for wrong width, invalid integer,
and unexpected quote. Scalar array repetition is evaluated once even at length
zero. Runtime source did not change; Miri was not rerun.

At `1b3b13a`, all three routes passed 1,311 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the CLI checks
above. The [fixed-page example](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/fixed-page/main.vro) exits zero with
empty stdout and stderr. It decodes the original array across a module boundary,
reports malformed headers before short payloads, and reuses storage only after
the payload's last use. Moving that write earlier rejects with B002. The array
tests also cover writable views, initialization order, return during construction,
negative and out-of-range indices, and an empty array of `never`. Runtime source
did not change; Miri was not rerun.

At `b65c055`, all three routes passed 1,306 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the CLI checks
above. The [mutable sort example](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/basics/sort.vro) uses a generic error
and preserves its output. Generalizing only the borrowed-sort helper's signature
gives the same `40\n30\n11\nC\nABC!` trace for partial permutation, retry, and
cleanup. Extraction after sorting (`tests/fixtures/function_values/indexed_refusal/retained_peer.vro`)
prints `BACBD` after returning the smallest row and destroying the other row.
The checker keeps candidate backings until the extracted row's last use rather
than trusting pre-sort index information; growth before that use rejects with
B002. Runtime source did not change; Miri was not rerun.

At `9b2265f`, all three routes passed 1,304 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the applicable
CLI checks. The generic comparator fixture (`tests/fixtures/function_values/indexed_refusal/main.vro`)
printed `XY\nB\n7\nABC` both through a single indexed call and through the
shared sortedness loop. The unrelated buffer grows before the error's key is
read; the actual error drops once after the rows are gone. Earlier key backing
growth rejects with B002. Other checker controls reject a second source pool,
a fresh row address as an older error, and a concrete exclusive error layout.
The sort example now checks sortedness with the generic comparator and preserves
its prior output. Runtime source did not change; Miri was not rerun.

At `a426c70`, all three routes passed 1,299 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the applicable
CLI checks. The generic CSV prefix receives text views with the writer in the second
slot and preserves exact diagnostics in both the generic and concrete versions.
The named error fixture still prints `XYZ\n1\nAAB` through two helpers with
reordered named arguments and keeps B002 for early backing growth. A scalar
selector prints `pass\nfail\n` without taking an input view. A function with two
opaque mutable writer inputs still rejects with T010. Runtime source did not
change; Miri was not rerun.

At `8b3fa4b`, all three routes passed 1,298 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the applicable
CLI checks. The generic byte writer fixtures (`tests/fixtures/traits/projected_write`)
print `XYZ\n1\nAAB` with a named refusal payload and `1\n2\nXYZ\nA\nAaBb`
when the second write refuses after swapping two backing views. A first-write
refusal instead prints `0\n1\nXYZ\nB\nAaBb`: the second write never runs.
The independent request can grow while the error is live. Checker-only B002
rejects growing an eligible error backing early; B003 rejects making the
fresh request the older error view. The CSV diagnostic helper uses the same
generic call sequence and keeps its exact stderr and status when refactored to
concrete `Stderr`. A separate macOS CLI control in both profiles printed `AAB`
when the first write populated an initially empty field from an existing shared
referent and the second returned that view; earlier growth rejected with B002.
Runtime source did not change; Miri was not rerun.

At `f4ba60b`, all three routes passed 1,293 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the applicable
CLI checks. The writable bound fixtures (`tests/fixtures/traits/bound_writable`)
print `12\nBAaBb` when a trait method swaps the receiver's two shared views and
`12\nAAaBb` when a helper with the same signature leaves them in place. Both
keep both candidate backings borrowed until the extracted view's last use; an
attempted early growth rejects with B002. Composed calls with a default print
`13\nAAaBb`; an argument that exits before activation prints `6\nAAaBb`.
An initially absent view can become present (`12\nK`), and a view reached through
another shared field can become the surviving value (`1\nAAB`). Checker-only
controls reject opaque owned mutation, unsupported exclusive descriptor layouts,
and a `Drop` call that exposes surviving loan-bearing storage. Runtime source
did not change; Miri was not rerun.

At `e6b0569`, all three routes passed 1,286 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the applicable
CLI checks. The [CSV report](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/csv-report/app/main.vro) and a refactor back to
positional error payloads produced the same count and sum output. Both refused
wrong-width rows and invalid integers with status 2, empty stdout, and the same
record-number messages on stderr. Tool-free inspection preserved the named field
names, types and order; formatting preserved the braced syntax. The
named-payload fixtures (`tests/fixtures/named_variants`) printed `21\n1\n2\nAAB`
for written-order initialization, declaration-order disposal, and a retained
view; `3\n7\n4\n5\n` for cancellation and complete disposal; and
`12\n8\n2\n8\n0\n` for reference matching and guard retry through an imported
case. Moving backing growth before the view's last use rejected with B002 under
`vero check`. Runtime source did not change; Miri was not rerun.

At `fc76124`, all three routes passed 1,280 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the applicable
CLI checks. The [sort example](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/basics/sort.vro) prints
`4\n0\n2\n11\n12\n30\n40\n` with either a method-local comparator using `Self`
or the same comparison moved to a free function. Nested captureless callbacks
in the trait method fixture (`tests/fixtures/function_values/lexical_methods.vro`)
use resolved `Self.Item` and print `AAB`; the returned view outlives the local
receiver and keeps its actual backing borrowed. The checker rejects earlier
backing growth with B002 and an attempt to capture `self` with T001. Runtime
source did not change; Miri was not rerun.

At `0167534`, all three routes passed 1,279 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the CLI checks
above. The mutable row fixture prints `22\n21\n34\n`: an extracted row and the
remaining rows drop once each, carrying the edits made through retained references
and a direct loop. Checker-only CLI variants reject early indexed removal and
early growth with B002, including after the cursor has ended. The runtime source
did not change; Miri was not rerun.

At `1abaa26`, all three routes passed 1,278 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the CLI checks
above. The Counter fixture exits 0 with no output; its formatted explicit-void
variant rejects with T001. The bare `Drop` test prints `1\n` after legal scalar
mutation and rejects surviving loan publication with B005. The associated writer
still prints `A\nAB` and rejects early growth of its actual backing, not of the
separate request. The CSV success and refusal traces and grayscale project test
are unchanged. Runtime source did not change; Miri was not rerun.

At `9f78ee4`, all three routes passed 1,273 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the CLI checks
above. The grayscale project passed its declared test and printed
`3x2\nmin 10\nmax 121\nhighlights 3\nmode 10\n` for the binary sample. Direct
iteration over affine elements printed `2\n4\n7\n` after legal List growth;
checker-only `B002` rejects moving the growth before the returned element's last
use, even though the cursor is already gone. Runtime source did not change. Miri
was not rerun.

At `82f252c`, all three routes passed 1,271 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the CLI checks
above. The pipe cleanup CLI printed `2\n1\n3\n13\n4\n93\n5\n11\n6\n7\n3\n`:
abandoned owners drop in reverse preparation order regardless of the slot's
written position; recovery proceeds to the call; a later refusal does not drop
a delivered owner twice. The formatted records listing still prints
`3\nname\nmode\nlimit\n` on success. Malformed input prints `invalid byte at 4\n`
and exits 2; a missing file writes `IoError.Open\n` to stderr and exits 1 with
empty stdout. The runtime source did not change. Miri was not rerun.

At `754b4d4`, all three routes passed 1,260 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the CLI checks
above. The indexed extraction fixture (`tests/fixtures/list_remove.vro`) checks
actual-owner transfer for stable removal and tail replacement, including a
runtime-selected index followed by further extraction. Removing with a held
element reference or writing through a surviving member's backing is rejected
with `B002`. Negative, large and empty out-of-range indices trap at the direct
call after evaluating the index; the CLI exits 70, prints only the index side
effect (`1\n`), and does not execute the list's element Drop hook. The padded-owner
runtime test checks allocation-free extraction, unchanged reservation and payload
identity, and the two cleanup orders. Seven focused standalone list runtime tests
passed Miri on macOS arm64 (`6c709eb428`, 2026-11-25); generated programs were
not run under Miri.

At `42870ac`, all three routes passed 1,257 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the CLI checks
above. The clear fixture (`tests/fixtures/list_clear.vro`) prints
`1\n2\n3\n4\n5\n`: three members drop in index order, the list is reused with a
new owner, and that owner drops only after extraction and disposal. A live
view or a still-held extracted owner blocks conflicting access (`B002`). A
saved append result cannot restore cleared members or erase later members; on
refusal it still owns its item. Allocation-refusal tests show that `clear`
and refilling reserved storage need no allocator, including for aligned
zero-sized items. The six focused standalone list runtime tests also passed
Miri on macOS arm64 (`6c709eb428`, 2026-11-25); this is not a Miri run of
generated programs.

At `1040e50`, all three routes passed 1,254 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the CLI checks
above. Passing the generic comparator functions directly to the borrowed sort
preserves `40\n30\n11\nC\nABC!` without typed pointer bindings. The same test
fixes the sort's refusal and row data to distinct named origins and verifies that
`vero check` rejects at the comparator argument (`T001`). The source pointer's
invocation origins are not exported into the caller. Miri was not rerun.

At `6a8cdac`, all three routes passed 1,253 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the CLI checks
above. The borrowed sort fixture (`tests/fixtures/function_values/borrowed_sort/main.vro`)
infers the sort's data origin from the typed comparator without fixing either
invocation origin. Refusal leaves a partial permutation. The retry sorts in the
opposite order while the refusal stays live, and the row list drops before the
caller uses the retained key. Both profiles print `40\n30\n11\nC\nABC!`, with
no final newline. Moving growth of the key's backing before its last use fails
`vero check` with `B002`. A checker unit test verifies that a failed adaptation
leaves no tentative origin link. The error is a concrete borrowing type, not
an opaque `E`. Miri was not rerun.

At `82b32ac`, all three routes passed 1,251 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the CLI checks
above, including shared bound call origins. The budget fixture (`tests/fixtures/nominal_callables/budget.vro`)
and its explicit `.call` refactor have the same output:
`10\n20\n31\n41\n1\n10\n20\n52\n51\n1\n61\n64\n5\n6\n71\n70\n8\n`.
The last five lines show the receiver and refusing operand evaluated in order,
then the two acquired owners dropped in reverse order without invoking the method.
The checker rejects direct invocation through a private method (`T001`) and an
exclusive invocation while a shared state loan is live (`B002`). Native controls
also invoke enum values projected from a tuple, a record and a list. Miri was not rerun.

At `cfd1e50`, all three routes passed 1,248 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the CLI
checks in the table. The lexical types fixture (`tests/fixtures/function_values/lexical_types.vro`)
prints `41\n42\n42\n39\n42\n` through two trait implementations, a body-only type
argument, and a callback that drops its actual affine input. Removing the
public trait, `Copy`, or `Sized` premise rejects the corresponding operation.
The lexical origins fixture (`tests/fixtures/function_values/lexical_origins.vro`)
prints `AAB`: the literal uses a declared outlives bound and the result retains
the actual backing until its last use. The missing bound and premature growth
are checker-only `B003` and `B002` controls. Miri was not rerun.

At `4f90157`, all three routes passed 1,246 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the CLI
checks in the table. The inline `map_err` fixture (`tests/fixtures/result_recovery/captureless_map_err.vro`)
prints `5\n21\n20\n5\n31\n30\n33\n32\n`: the success skips conversion and the
refusal converts and drops the actual error once. On each route, replacing the
named `before` comparator in the [sort example](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/basics/sort.vro)
with `fn[]` and formatting the result preserves `4\n0\n2\n11\n12\n30\n40\n`.
The native and checker controls cover independent literal identities, local
`return` and `?`, lexical shadowing, and loan retention (`B002`). Inspection
checks unused literal bodies without adding anonymous declarations to the API.
Miri was not rerun.

At `312206b`, all three native routes passed 1,240 locked workspace tests per
profile, workspace and standalone runtime formatting and strict Clippy, and the
CLI checks in the table. The text result fixture (`tests/fixtures/traits/bound_shared/borrowed_text.vro`)
keeps `é\néBC` when the requirement adds a phantom origin and the caller fixes
it and the returned view's origin explicitly. Elided receiver and hint origins
take no written slots. Checker-only controls reject excess origin arguments,
an unresolved phantom (`T001`), and a short input supplied to an explicitly
static origin (`B003`). Native Linux x86-64 was requalified in Podman, not on
bare-metal Fedora; Miri was not rerun.

At `0bb15ab`, macOS arm64 and Debian 13 Linux arm64 each passed all 1,239
locked workspace tests per profile, workspace and standalone runtime formatting
and strict Clippy, and the same project and call CLI checks. The new shared
bound calls were rejected with `T010` before this change. The
borrowed error fixture (`tests/fixtures/traits/bound_shared/borrowed_error.vro`)
prints `one\ntwo\nok\nE\nA\none\nW\nA\nABC`: `?` skips the second call after
the first refusal, and the final error allows growth of the request and receiver
configuration after the receiver goes out of scope. The
direct text result (`tests/fixtures/traits/bound_shared/borrowed_text.vro`)
prints `é\néBC`, preserving a multibyte view through a bound call. Both results
block growth of their actual backing until their last use (`B002`). Returning
an unrelated view fails with `B003`; a requirement allowing a view from an opaque
receiver is still outside the supported subset. Linux x86-64 and Miri were not
rerun.

At `b704a6d`, macOS arm64 and Debian 13 Linux arm64 each passed all 1,237
locked workspace tests per profile, workspace and standalone runtime formatting
and strict Clippy, and the records, CSV, grayscale, defaults and `Write` CLI
checks. The shared bound fixture (`tests/fixtures/traits/bound_shared/main.vro`)
was rejected with `T010` before this change. It now composes calls on two concrete
implementations through a generic helper and a fixed pointer to that helper.
The trace `2\n31\n32\n7\n20\n31\n32\n20\n20\n64\nABC` observes named arguments
in written order, cancellation before invocation, and later buffer growth.
Changing the imported requirement's default changes only `64` to `61`.
Checker-only `B002` still rejects a later operand that conflicts with a prepared
view, and `B003` rejects a short view for a declared static input. Exclusive
receiver and associated error calls such as `W: Write` remain outside this
subset. Linux x86-64 and Miri were not rerun.

At `3c9cc71`, macOS arm64 and Debian 13 Linux arm64 each passed all 1,235
locked workspace tests per profile, workspace and standalone runtime formatting
and strict Clippy, and the records, CSV, grayscale, default argument and `Write`
CLI checks. The bound iterator and conversion relays now check the whole invoked
interface rather than recovering the invocation origin from the receiver. The
new concrete `Write` fixture (`tests/fixtures/traits/write/associated_error.vro`)
prints `A\nAB`: its error outlives the writer, allows growth of the unrelated
request buffer, and prevents growth of the actual backing buffer until the last
use. An early backing-buffer growth fails checker-only with `B002`. Generic
bound `Write` calls remain unsupported. Linux x86-64 and Miri were not rerun.

At `a384143`, macOS arm64 and Debian 13 Linux arm64 each passed all 1,234
locked workspace tests per profile, plus workspace and standalone runtime
formatting and strict Clippy. `Stdout` and `Stderr` implement the minimal
`std.io.Write` trait through their existing writes. The
native fixture (`tests/fixtures/traits/write/main.vro`) checks exact bytes
including NUL and `\xff` on both streams, empty writes, and `IoError.Write`
on a read-only stderr descriptor. The same qualified call on a user-defined
budget sink returns its own refusal type without losing the accepted count.
The CSV diagnostic helper uses the trait, preserving the exact record and byte
position errors and exit status 2 without partial stdout. Records, CSV count
and sum, grayscale, and default argument CLI checks also passed. Generic bound
`Write` calls are not yet supported. Linux x86-64 and Miri were not rerun.

At `bcc3d2c`, macOS arm64 and Debian 13 Linux arm64 each passed all 1,233
locked workspace tests per profile, plus workspace and standalone runtime
formatting and strict Clippy. The records, CSV and grayscale CLIs and the free
and inherent default fixtures retained their exact results. The
concrete trait fixture (`tests/fixtures/default_traits/main.vro`) omits two
arguments at a qualified call and uses the requirement's labels for overrides,
even though the implementation uses different names and the receiver has an
inherent method of the same name. Editing the imported requirement's amount
from 2 to 4 changes the omitted increment, not the inherent or explicit
increments. Tool-free inspection shows the requirement's scalar and text
literals. Checker-only `T010` still rejects a default declared on an override
or an unsupported generic bound call. Linux x86-64 and Miri were not rerun.

At `256aff5`, macOS arm64 and Debian 13 Linux arm64 each passed all 1,231
locked workspace tests per profile, plus workspace and standalone runtime
formatting and strict Clippy. The records, CSV and grayscale CLIs and both
free-function default fixtures retained their exact results. The
inherent counter fixture (`tests/fixtures/default_members/main.vro`) covers
omission on an associated factory, a dot call and a qualified call. It prints
named operands in written order, still accepts a read during receiver
reservation, and never calls the method if a later argument returns. Editing
one default changes the omitted increments but not the explicit multipliers or
the full-arity pointer call's increment. Checker-only `B002` still rejects a
live conflicting receiver loan; `T001` rejects pointer omission. Linux x86-64
and Miri were not rerun.

At `81ebc81`, macOS arm64 and Debian 13 Linux arm64 each passed all 1,228
locked workspace tests per profile, plus workspace and standalone runtime
formatting and strict Clippy. The records and grayscale CLIs and scalar-default
checks retained their exact results. The CSV report's refusals kept status 2 and
empty stdout, with the exact record or byte position on stderr. The
view defaults fixture (`tests/fixtures/default_views/main.vro`) omitted a raw
separator containing `\xff` and a validated UTF-8 suffix at the same call. It
also returned an omitted view through an elided origin. Tool-free inspection
reported the escaped literals. Changing the default separator changed only the
calls that omitted it. The caller could grow a buffer after the last use of a
returned view; moving growth before that use failed with checker-only `B002`,
even though the other possible supplier was a static default. Linux x86-64 and
Miri were not rerun.

At `7511e31`, macOS arm64 and Debian 13 Linux arm64 each passed all 1,226
locked workspace tests per profile, plus workspace and standalone runtime
formatting and strict Clippy. The records CLI and project test passed, and the
grayscale CLI retained its exact output. The CSV report printed `"a",2` in
count mode with the omitted argument and `"a",5` when summing an explicitly
selected column, with the corresponding CSV headers and no stderr. The
default argument fixture (`tests/fixtures/default_arguments/main.vro`)
checks signed, unsigned, floating-point and boolean defaults, written operand
order, and cleanup of a prepared owner when a later argument returns. Changing
the imported scale default from 2 to 5 changed only the omitted call; the
full-arity pointer call was unchanged. Tool-free inspection showed the checked
value in text and JSON; checker-only `T001` rejected omitting a pointer argument.
Linux x86-64 and Miri were not rerun.

At `1a1bf1f`, macOS arm64 and Debian 13 Linux arm64 each passed all 1,223
locked workspace tests per profile, workspace and standalone runtime formatting
and strict Clippy, and both records CLI checks and the project test. The
[grayscale project](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/pgm-inspect/README.md) passed format, library
and application checks, tool-free inspection, build, run, and project test
from an unrelated working directory. Moving its private header helpers into
the analysis file left the inspected API, native output, and test unchanged.
The whitespace-pixel sample printed `3x2`, `min 10`, `max 121`, `highlights 3`,
and `mode 10` with no stderr. Trailing data produced status 2 and a typed
size-error message on stderr with no stdout. The affine slice traversal printed
`2`, `4`, and `7` once each; checker-only `B002` rejected growth before the last
use of the returned element. Linux x86-64 and Miri were not rerun.

At `0f5a5ac`, macOS arm64 and Debian 13 Linux arm64 each passed all 1,220
locked workspace tests per profile, workspace and standalone runtime formatting
and strict Clippy, and the records project CLI checks. The paired owning and
borrowed loops loaded one embedded `std.iter`, passed tool-free inspection and
a formatter round trip, and printed exactly two `release: Owner` lines with
no stderr. Checker-only controls rejected early document replacement with
`B002`, a value-bearing break with `T001`, and a partial item pattern with
`T004`. Linux x86-64 and Miri were not rerun.

At `4bfba50`, macOS arm64 and Debian 13 Linux arm64 each passed all 1,216
locked workspace tests per profile, workspace and standalone runtime formatting
and strict Clippy, and the records project CLI checks. The paired application
stepped both conversions through the same projected-cursor helper and printed
exactly two `release: Owner` lines without stderr. Inspection did not need
native tools and showed `I.Iter: iter.Iterator`. Checker-only controls rejected
early ticket and document backing writes with `B002`, and a result naming the
wrong sibling with `T010`. Linux x86-64 and Miri were not rerun.

At `228d02d`, macOS arm64 and Debian 13 Linux arm64 each passed all 1,214
locked workspace tests per profile, workspace and standalone runtime formatting
and strict Clippy, and the records project CLI checks. The paired CLI caller
loaded one `<std/iter.vro>` and converted both cursor types through one shared
helper. It printed exactly two `release: Owner` lines with no stderr.
Tool-free inspection retained `Iter: std::iter::Iterator[Item = Self.Item]`.
Checker-only CLI controls kept `B002` for early ticket and document backing
writes, `B003` for a mismatched document item origin, and `T010` for an extra
move and a nonstandard lookalike trait. Linux x86-64 and Miri were not rerun.

At `da87f07`, macOS arm64 and Debian 13 Linux arm64 each passed all 1,212
locked workspace tests per profile, workspace and standalone runtime formatting
and strict Clippy, and the records project CLI checks. Both CLI profiles on each
platform checked, built, and ran the owning and document cursor fixtures with
explicit `into_iter` conversion. The owning cursor still printed `release: Owner`
twice, each with a newline, and the document cursor succeeded silently.
Tool-free inspection showed `Iter: Iterator[Item = Self.Item]` in the checked
interface. Checker-only CLI controls rejected early ticket and document
backing writes (`B002`), a missing exact trait and a different item type
(`T001`), and the same physical item type with a different origin (`B003`).
Linux x86-64 and Miri were not rerun.

At `1212eda`, macOS arm64 and Debian 13 Linux arm64 each passed all 1,206
locked workspace tests per profile, workspace and standalone runtime formatting
and strict Clippy, and the records project CLI checks. Both CLI profiles on each
platform also checked, built, and ran the owning cursor, document cursor, and
permuted-override fixtures. The owning cursor printed `release: Owner` twice,
each with a trailing newline. The document and permutation controls completed
silently. Inspection kept `I.Item` in the bound relay's public result.
Checker-only CLI controls kept `B002` for the early ticket-backing write and the
early document replacement, `B003` for the wrong item origin, and `T010` for an
unused two-call relay. The workspace also covers the untouched cursor's cleanup
after an immediate `None`. Linux x86-64 and Miri were not rerun.

At `1094478`, macOS arm64 passed all 1,202 locked workspace tests per profile,
workspace and standalone runtime formatting and strict Clippy, and the records
project CLI checks. The associated item relay (`tests/fixtures/traits/projection/main.vro`)
inferred the subject from a mutable cursor and printed `projected owner` once,
with a trailing newline. Both CLIs also ran the implicit shared borrowing and
exclusive reborrowing controls. Checker-only controls rejected early backing
mutation (`B002`), an unrelated projected origin (`B003`), a wrong item type,
and an item-only call without a known subject (both `T001`). The focused trait
suite covers independent result context, operand evaluation order and divergence.

Debian 13 Linux arm64 (OrbStack, Rust 1.100.1, LLVM 23.1.2) passed the 16 trait
and six inspection tests per profile, plus the same records and projected-item
CLI checks. Full Linux workspaces and Miri were not rerun. Calls through a bound
are not exercised by this checkpoint.

At `f3ce401`, macOS arm64 passed all 1,200 locked workspace tests in each
profile with Rust 1.100.1 and Homebrew LLVM 23.1.6. Workspace and standalone
runtime formatting and strict Clippy passed. Both CLIs matched records output
and passed the project test. The associated item relay (`tests/fixtures/traits/projection/main.vro`)
printed `projected owner` once, with a trailing newline. The backing write before
cleanup rejected with `B002`, and forming a pointer against the wrong equation
rejected with `T001`. Inspection shows `I.Item` in parameter and result types
without adding an explicit binder. The nominal head permutation test covers
both type and origin slots.

The same source passed the 14 focused trait and six inspection tests per
profile on Debian 13 Linux arm64 (OrbStack, Rust 1.100.1, LLVM 23.1.2). Both CLI
profiles checked and ran the records and projected-owner callers with the
same expected output and passed the records project test. This is not a full
Linux workspace gate. Linux x86-64 and Miri were not rerun. Neither platform
qualifies calls through a bound or inference of a projection subject.

At `43e8e66`, macOS arm64 passed all 1,196 locked workspace tests in each
profile with Rust 1.100.1 and Homebrew LLVM 23.1.6. Workspace and standalone
runtime formatting and strict Clippy passed. Both CLIs checked the staged
records project, matched the expected list and lookup output, and passed the
project test. The trait-bound caller (`tests/fixtures/traits/requirements/main.vro`)
printed `owning` once, with a trailing newline. Both profiles reported `B002`
at the premature backing write and `T001` for a missing implementation at a
named call and at pointer formation. Inspection JSON retained the trait's local
alias in both bounded signatures. The helper forwards a supplied owner; it does
not dispatch on the bound or project an associated item. Linux and Miri were
not rerun.

At `e333686`, macOS arm64 passed all 1,192 locked workspace tests in both
profiles with Rust 1.100.1 and Homebrew LLVM 23.1.6. Workspace and standalone
runtime formatting and strict Clippy, local docs checks, and the records CLI
passed. Both profiles matched baseline output for selected List pops and
absent/present member cleanup, kept all three exact `B002` diagnostics, and
ran the hidden-actual and explicit-release controls unchanged. A scratch probe
without the old hook selector passed all 1,189 prior tests. Separately disabling
shape invalidation let the stale-order mutation check; it was not executed.
The bounded model now distinguishes non-publishing disposal from retention
after an ordinary consuming store. No runtime or language-contract change.
Linux and Miri were not rerun.

At `03fd7c8`, macOS arm64 passed all 1,189 locked workspace tests in both
profiles with Rust 1.100.1 and Homebrew LLVM 23.1.6. Workspace and standalone
runtime formatting and strict Clippy, local docs checks, and the records CLI
passed. Both baseline CLIs at `1c02485` rejected the nested opaque observer
with `B002` and the opaque List-pop hook with `T010`. Both new profiles ran
the isolated routes and the combined fixture (`tests/fixtures/drop/cleanup_hidden_actuals.vro`)
with exact output, including actual callback publication and the surviving
List member. Checker-only mutations still report `B002` at `alternate`
before cleanup or while the callback's new backing is live. The explicit-release
collection output is unchanged. Metadata-address routing is unchanged. No
runtime or language-contract change. Linux and Miri were not rerun.

At `e51b632`, macOS arm64 passed all 1,187 locked workspace tests in both
profiles with Rust 1.100.1 and Homebrew LLVM 23.1.6. Workspace and standalone
runtime formatting and strict Clippy, local docs checks, and the records CLI
passed. Both profiles ran the implicit descriptor and family slot fixtures
with exact output, including the explicit `drop` refactor and the unchanged
explicit-release collection example. The two checker-only mutations still
reject with `B002` at `alternate`, one before scheduled cleanup and one after an
ordinary publishing call. A disposable `List.pop` hook still removed an item
from its caller's list; shape-effect and hidden-reach routing remain in place.
No runtime or language-contract change. Linux and Miri were not rerun.

At `1e67078`, macOS arm64 passed all 1,185 locked workspace tests in both
profiles with Rust 1.100.1 and Homebrew LLVM 23.1.6. Formatting and strict
Clippy for the workspace and standalone runtime, local docs checks, and the
records CLI passed. Both profiles ran the local and dying assignment control (`tests/fixtures/drop/aggregate_assignment.vro`)
and the resident-lending and explicit-release controls with exact output.
Checker-only cases matched `B005` at the three aggregate or opaque assignment
targets and at the retired Pool's write. The two held-checkout cases still
reject with `B002`. Legacy implicit hook routing is unchanged. Linux and Miri
were not rerun.

At `1a97f3f`, macOS arm64 passed all 1,183 locked workspace tests in both
profiles with the same toolchain. Formatting, strict Clippy, local docs checks,
and the records CLI passed. All ten suites that used the shared publishing Pool
now use the resident pool fixture (`tests/fixtures/resident_pool.vro`).
Both profiles matched the affine constructor, four conditional List-forwarding
cases, and nested lending traces; the live-recheckout negatives remain
checker-only. A scratch debug workspace also passed all 1,183 tests with the
whole-pool resident representation, explicit liveness controls and the
aggregate assignment guard. This commit did not change the production checker
or runtime. Linux and Miri were not rerun.

At `076f696`, macOS arm64 passed all 1,183 locked workspace tests in both
profiles with Rust 1.100.1 and Homebrew LLVM 23.1.6. Formatting, strict
workspace and standalone runtime Clippy, local docs checks, and the records
CLI passed. Both profiles ran the old and migrated payload-hook fixtures
with identical output and matched ten checker-only diagnostics by code,
message, and highlighted operation. Removing only the observing hook also
makes the cleanup-retention control check. All 11 `resources_example`
tests passed in a scratch checkout with the aggregate-assignment guard;
the shared legacy Pool still rejects there. No production checker or
runtime change. Linux and Miri were not rerun.

At `d5bfd12`, macOS arm64 passed all 1,183 locked workspace tests in both
profiles with Rust 1.100.1 and Homebrew LLVM 23.1.6. Formatting, strict
workspace and standalone runtime Clippy, local docs checks, and the records
CLI passed. Both profiles checked and ran the standalone Result lease and
same-parameter pair with unchanged output. The backing-retention `B002`
controls and all four getter diagnostics are unchanged. Explicit disposal
leaves the pool empty and runs the payload hook once. In a scratch checkout,
the aggregate assignment guard rejected the original Result hook at
`self.pool.free`; all ten migrated `family_variants` tests passed under that
guard. The shared legacy Pool still rejects under the same probe. No
production checker or runtime change. Linux and Miri were not rerun.

At `0e52962`, macOS arm64 passed all 1,183 locked workspace tests in both
profiles with Rust 1.100.1 and Homebrew LLVM 23.1.6. Formatting, strict
workspace and standalone runtime Clippy, local docs checks, and the records
CLI passed. Both profiles rejected all nine writable-reach cases with `B005`
at the call, including named and `fnptr` calls and opaque owning arguments.
Neither profile rejected the abandoned invocation. Both checked and ran the
legal call control (`tests/fixtures/drop/transitive_calls.vro`) and the
existing descriptor-assignment control with exact output. No runtime or
language-contract change. Linux and Miri were not rerun.

At `18181fa`, macOS arm64 passed all 1,180 locked workspace tests in both
profiles with Rust 1.100.1 and Homebrew LLVM 23.1.6. Formatting, strict
workspace and standalone runtime Clippy, local docs checks, and the records
CLI passed. Both profiles rejected six descriptor assignments in `Drop` with
`B005`; semantic assertions locate each destination. Both profiles ran the
dying and local storage control (`tests/fixtures/drop/descriptor_assignment.vro`)
and the single-owner and imported inventory controls with exact output.
Ordinary publication after opaque transport still retains supplier loans.
Aggregate and opaque assignment and transitive call checks remain open. Linux
and Miri were not rerun.

At `3775b31`, macOS arm64 passed all 1,178 locked workspace tests in both
profiles with Rust 1.100.1 and Homebrew LLVM 23.1.6. Formatting, strict
workspace and standalone runtime Clippy, local docs checks, and the records
CLI passed. Both profiles checked and ran the staged packed collection
programs with unchanged output. A scalar cleanup hook reads shared data;
the backing is reusable after the packed owner dies. A separate consuming
call installs the recovered reference after a generic pack/pop round trip.
Checker-only controls still reject backing mutation (`B002`) and
short-lived storage suppliers (`B003`). No compiler or runtime change.
Linux and Miri were not rerun.

At `8eb8d3a`, macOS arm64 passed all 1,178 locked workspace tests in both
profiles with Rust 1.100.1 and Homebrew LLVM 23.1.6. Formatting, strict
workspace and standalone runtime Clippy, local docs checks, and the records
CLI passed. Both profiles checked and ran the staged field cleanup and
explicit publication programs with identical output. Checker-only controls
still reject temporary-source escape (`B003`) and growing a backing owner
while a published field view is live (`B002`). No compiler or runtime change.
Linux and Miri were not rerun.

At `11876b5`, macOS arm64 passed all 1,178 locked workspace tests in both
debug and release with Rust 1.100.1 and Homebrew LLVM 23.1.6. Workspace and
standalone runtime formatting and strict Clippy, local docs checks, and the
records CLI passed. Both profiles checked and ran the staged
borrowed diagnostic fixtures (`tests/fixtures/borrowed_lease_diagnostics/`)
with unchanged output for direct, nested, packaged, relay, and indirect
ByteView/TextView recovery, including optional messages. The migrated callers
release their leases explicitly. Existing `B002` controls still protect
held diagnostics, pool backing, and saved message copies. A separate native
control verifies that a refusal can discard an owner with a non-publishing
hook and carry only its diagnostic. No compiler or runtime change. Linux and
Miri were not rerun.

At `f7a1610`, macOS arm64 passed all 1,177 locked workspace tests in both
debug and release with Rust 1.100.1 and Homebrew LLVM 23.1.6. Workspace and
standalone runtime formatting and strict Clippy, local docs checks, and the
records CLI passed. Both profiles checked and ran the staged
writable-message fixtures (`tests/fixtures/borrowed_lease_writable_messages/`)
with unchanged output for ByteView, TextView, initially absent messages,
opaque leases carrying views, and the independent swapped-slot route.
Explicit release returns each recovered owner to its own pool. Checker-only
`B002` probes still reject backing mutation after release and a write that
assumes the diagnostic's message stayed absent. No compiler or runtime change.
Linux and Miri were not rerun.

At `58e5ab0`, macOS arm64 passed all 1,177 locked workspace tests in both
debug and release with Rust 1.100.1 and Homebrew LLVM 23.1.6. Workspace and
standalone runtime formatting and strict Clippy, local docs checks, and the
records CLI passed. Both profiles checked and ran the staged
mutable diagnostic fixtures (`tests/fixtures/borrowed_lease_mutable_diagnostics/`)
with unchanged output for direct, owned-control, explicit-child, and joint-port
routes. The first three now release both recovered owners explicitly. The
checker-only probes still reject use of a moved parent (`B001`) and conflicting
access to the retained diagnostic or pool backing (`B002`). No compiler or
runtime change. Linux and Miri were not rerun.

At `e0b4edd`, macOS arm64 passed all 1,177 locked workspace tests in both
debug and release with Rust 1.100.1 and Homebrew LLVM 23.1.6. Workspace and
standalone runtime formatting and strict Clippy, local docs checks, and the
records CLI passed. Both profiles checked and ran the staged
observing diagnostic fixtures (`tests/fixtures/borrowed_lease_resource_diagnostics/`).
The ByteView and TextView runs with and without replacement matched their
prior output byte for byte. The cancellation fixture (`tests/fixtures/borrowed_lease_resource_diagnostics/cancel.vro`)
verified that the prepared lease's pool stays empty and the diagnostic still
observes its original message. Its continuing path releases both recovered
leases. Premature mutation of the observed backing was checker-only and
rejected with `B002`. No compiler or runtime change. Linux and Miri were not
rerun.

At `7d427c0`, macOS arm64 passed all 1,177 locked workspace tests in both
debug and release with Rust 1.100.1 and Homebrew LLVM 23.1.6. Workspace and
standalone runtime formatting and strict Clippy, local docs checks, and the
records CLI passed. Both profiles checked and ran the staged
imported recovery fixtures (`tests/fixtures/borrowed_lease_recovery/`)
with unchanged output, including direct, nested, packaged, and distinct-owner
routes. The shared-control variants ran in the semantic suite. Checkout while a
lease is retained and backing mutation after release still reject with `B002`
in checker-only probes. A separate native control verifies same-type recovery
with non-publishing disposal of the unused state. No compiler or runtime change.
Linux and Miri were not rerun.

At `69650cc`, macOS arm64 passed all 1,176 locked workspace tests in both
debug and release with Rust 1.100.1 and Homebrew LLVM 23.1.6. Workspace and
standalone runtime formatting and strict Clippy, local docs checks, and the
records CLI passed. Both profiles checked and ran the
record (`tests/fixtures/field_transfers/resources.vro`) and
tuple (`tests/fixtures/tuples/resources.vro`) extraction programs with
unchanged output. Ordinary explicit release permits recheckout after partial
moves and after the tuple's generic refusal; both checker-only controls still
reject premature backing mutation with `B002`. No compiler or runtime change.
Linux and Miri were not rerun.

At `98693b4`, macOS arm64 passed all 1,176 locked workspace tests in both
debug and release with Rust 1.100.1 and Homebrew LLVM 23.1.6. Workspace and
standalone runtime formatting and strict Clippy, local docs checks, and the
records CLI passed. Both profiles ran the migrated boolean-region,
`let`-`else`, and match-guard cleanup controls with unchanged output. The
boolean cleanup fixture (`tests/fixtures/bool_regions/cleanup_releases_backing_without_retargeting_frozen_bits.vro`)
also passed CLI check and run. A separate explicit publication test reads the
reference installed by an ordinary call and checks that a conflicting write
before the read rejects with `B002`. The compiler and runtime are unchanged;
general assignment and transitive calls in `Drop` are still open. Linux and
Miri were not rerun.

At `1399e3e`, macOS arm64 passed all 1,175 locked workspace tests in both
debug and release with Rust 1.100.1 and Homebrew LLVM 23.1.6. Workspace and
standalone runtime formatting and strict Clippy, local docs checks, and the
records and lease collection CLIs passed. Both profiles checked and ran the
initialized exchange fixture (`tests/fixtures/drop/initialized_exchange.vro`):
reference exchange in dying fields and locals, scalar exchange in surviving
storage, and ordinary loan transport. The migrated external-slot clear ran as
an explicit operation with unchanged output. Five publishing exchange probes
rejected with `B005` in checker-only runs. General assignment and transitive
calls are not qualified by this checkpoint. Linux and Miri were not rerun.

At `c385e5c`, macOS arm64 passed all 1,173 workspace tests in both debug and
release with Rust 1.100.1 and Homebrew LLVM 23.1.6. Workspace and standalone
runtime formatting and strict Clippy, local docs checks, and the records and
lease collection CLI checks passed. Both profiles checked and ran the migrated
Option pool (`tests/fixtures/option_resources/use.vro`) and
`ok_or` (`tests/fixtures/option_resources/ok-or.vro`) controls with unchanged
output. Legal cleanup appends and ordinary explicit append ran natively;
loan-bearing append to surviving storage from a hook was checker-only. This
checkpoint does not qualify non-publication through stores, exchange or calls.
Linux and Miri were not rerun.

At `3f6ce61`, macOS arm64 passed all 1,171 workspace tests in both debug and
release with Rust 1.100.1 and Homebrew LLVM 23.1.6. Workspace and standalone
runtime formatting and strict Clippy, local docs checks, and the records CLI
passed. Both profiles checked and ran the migrated [exclusive borrowed-buffer caller](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/resources/borrowed_leases.vro)
with unchanged output, along with the other lease collection callers. The suite
tested repeated imported execution and an alternative whole-owner helper.
Separate staged-runtime probes denied the first list payload allocation and
forced refusal before the second push could modify the list; both reached the
caller's status-5 path. The latter is not evidence of second-push allocation.
Linux and Miri were not rerun.

At `4e58c1a`, macOS arm64 passed all 1,170 workspace tests in both debug and
release with Rust 1.100.1 and Homebrew LLVM 23.1.6. Workspace and standalone
runtime formatting and strict Clippy, local docs checks, and the records CLI
passed. Both profiles checked and ran the [fallible two-pool drain](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/resources/explicit_list.vro)
and matched the previous output of the other three lease collection callers.
A disposable native probe refused the borrowed batch's first payload allocation
in the staged runtime, then released the returned lease and checked out both
pools. The indexed-write conflict and the ordinary forwarding probe were
checker-only. Linux and Miri were not rerun.

At `05e7684`, macOS arm64 passed all 1,169 workspace tests in both debug and
release with Rust 1.100.1 and Homebrew LLVM 23.1.6. Workspace and standalone
runtime formatting and strict Clippy, local docs checks, and the records CLI
passed. Both profiles checked and ran the explicit-release [owned-buffer](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/resources/leases.vro)
and [shared-view](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/resources/views.vro) examples with unchanged
output. Both also ran the [explicit List drain](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/resources/explicit_list.vro)
and the then-existing legacy borrowed-lease example.
Saved-refusal conflict probes were checker-only. Linux and Miri were not rerun.

At `c8d6a9a`, macOS arm64 passed all 1,168 workspace tests in both debug and
release with Rust 1.100.1 and Homebrew LLVM 23.1.6. Workspace and standalone
runtime formatting and strict Clippy, local docs checks, and the records CLI
passed. Both profiles ran the [explicit List drain](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/resources/explicit_list.vro)
with a local move and the then-existing legacy borrowed-lease example.
The qualification covers whole local replacement and still rejects stale order
after an indexed update. Linux and Miri were not rerun.

At `2398c4c`, macOS arm64 passed all 1,167 workspace tests in both debug and
release with Rust 1.100.1 and Homebrew LLVM 23.1.6. Workspace and standalone
runtime formatting and strict Clippy, local docs checks, and the records CLI
passed. Both profiles ran the [two-pool borrowed drain](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/resources/explicit_list.vro)
and the then-existing legacy borrowed-lease example.
The new tests cover reassignment, vacancy, and old contents without crediting
a specific payload-to-pool mapping. Larger inventories and custom cleanup are
not qualified by this checkpoint. Linux and Miri were not rerun.

At `4b9fbdd`, macOS arm64 passed all 1,164 workspace tests in both debug and
release with Rust 1.100.1 and Homebrew LLVM 23.1.6. Workspace and standalone
runtime formatting and strict Clippy, local docs checks, and the records CLI
passed. Both profiles ran the [generic List drain](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/resources/explicit_list.vro)
and the then-existing legacy borrowed-lease example.
The semantic suite covers early exits and stops conflicting access to live
backings and getters. This does not qualify multi-pool exclusive recheckout or
non-publishing `Drop`. Linux was not rerun.

At `4755432`, macOS arm64 passed all 1,161 workspace tests in both debug and
release with Rust 1.100.1 and Homebrew LLVM 23.1.6. Formatting, strict Clippy
(including the standalone runtime), and local docs checks passed. Both profiles
passed the records CLI gates and ran the [explicit List release example](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/resources/explicit_list.vro).
The padded-owner and zero-sized List pop runtime tests also passed under Miri
(`6c709eb428`) with both default aliasing checks and Tree Borrows. Miri ran the
Rust runtime tests, not generated Vero code. Linux was not rerun.

At `47ca934`, macOS arm64 passed all 1,151 workspace tests in both debug and
release with Rust 1.100.1 and Homebrew LLVM 23.1.6. The totals include 272
library, 29 bounded-model, four inspection, 54 native, one runtime launcher,
and 791 semantic tests per profile. Workspace and standalone runtime formatting
and strict Clippy, local documentation checks, the records CLI gates, and both
explicit-release resource examples passed. The inspection suite verifies a
library target without `main` or native tools. No Linux, `List.pop`, or general
non-publishing `Drop` qualification is implied.

The parameterized trait implementation passed 1,131 workspace tests per profile
on macOS arm64 (Rust 1.100.1, LLVM 23.1.6). Both profiles checked, built, and ran
the owned cursor, ran the document cursor, and passed the records CLI gates.
Standalone runtime tests (23), formatting, strict Clippy, and local docs checks
passed. Linux was not rerun.

At `c91e19b`, the concrete trait-call slice passed 1,128 workspace tests per profile on
macOS arm64 (Rust 1.100.1, LLVM 23.1.6): 272 library, 29 bounded-model, 54
native, one runtime launcher, and 772 semantic tests. All 23 standalone runtime
tests, workspace and standalone runtime formatting and strict Clippy, and local
docs checks passed. Both CLI profiles checked the records list caller, ran the
list and query callers and the records project test, checked and ran parsed
reload, and checked, built, and ran the row cursor. Each built cursor also
exited zero without output when run separately. This does not advance Linux
qualification.

At `b25db37` on macOS arm64, all 1,040 workspace tests passed in debug and
release (264 library, 29 bounded-model, 51 native, one runtime launcher, and
695 semantic), with Rust 1.100.0 and Homebrew LLVM 23.1.6. Workspace formatting,
strict Clippy, and docs checks passed. The native suite exercised the CSV count
and sum reports, bounded stdin, and exact Unix argument bytes. Focused records
runs passed in both profiles after the final caller refactor. This run did not
repeat the standalone lint gates or advance the Linux checkpoints.

At `e3ed636` on macOS arm64, all 1,032 workspace tests passed in each profile
(264 library, 29 bounded-model, 44 native, one runtime launcher, and 694 semantic).
Rust 1.100.0 and Homebrew LLVM 23.1.6 were used. Workspace Clippy and formatting,
plus separate runtime Clippy and rustfmt, passed. Both CLI profiles also checked
and ran the records project from a clean source archive, including its named
parser dependency, both executable targets, the public integration test, and
in-module parser tests. This is a project-workflow checkpoint, not qualification
of unimplemented module features.

At `cc3e8b5` on Linux arm64, all 1,032 workspace tests passed in each profile
on the default thread stack. Before the checker fix, the bounded nested-match
case in `excessive_syntax_nesting_is_a_diagnostic_not_a_stack_abort` aborted in
debug checking on that stack. The clean Debian 12 container used Rust 1.100.0
and LLVM 23.1.6 (`clang-23`, `llvm-23`, and `mlir-23-tools` from apt.llvm.org).
Both CLI profiles checked the records project, produced the expected list and
lookup output, and passed the public integration and in-module parser tests.

At `cc4900c` on native Linux x86-64, all 1,032 workspace tests passed in each
profile, including the nested-match regression and platform source selection.
The clean Debian 13 container used Rust 1.100.0 and LLVM 23.1.6 from apt.llvm.org.
Both CLI profiles checked and ran the records targets, passed both records test
projects, and checked, tested, and built the [reservations project](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/README.md#room-reservations)
from outside its source tree. The built reservations executables produced the
expected output byte for byte.

A separate macOS arm64 install-to-executable check at `efc6552` installed
`vero` with `cargo install --locked --offline --path` into a temporary prefix.
With the compiler source removed, the installed CLI checked, tested, and built
an external copy of the reservations project. Its relocated binary produced
exact output with a cleared environment and only `/usr/bin:/bin` on `PATH`.
`otool -L` reported only the system `libSystem` dependency for that binary;
this does not establish compatibility with earlier macOS versions or other hosts.

An earlier focused Linux arm64 check used the `rust:1.99.1-bookworm` container on OrbStack
and the source at `7a9a5d1` plus the canonical-import deduplication change. All
264 library tests passed, the records project checked, and `check --list-sources`
selected a Linux implementation without parsing an invalid macOS counterpart.
No LLVM tools were used for that check.

At 72ea8d8, the workspace suites passed 970 tests in each profile: 255 library,
28 bounded-model, 34 native, one standalone runtime launcher and 652 semantic tests.
Generated programs used optimization level 2 in both profiles. Latest-stable update,
workspace formatting and strict all-target Clippy, separate runtime rustfmt/clippy-driver,
and standalone allocator/I/O tests passed. Relative links and anchors passed across
17 changed documents.

Both CLI profiles checked and built tests/fixtures/void/main.vro with its imported
helpers.vro, separately executed the binaries, and used run. Output was 1/11/12/4,
one number per line: logical zero-sized List length, cancelled-argument cleanup,
ordinary generic destruction, and the updated counter. The route combines omitted
free/inherent/Drop results, ordinary unary and nullary pointers, identical void/empty-
tuple generic types, references and Result payloads. Formatting checks covered both
fixtures and std/{core,option,alloc}.vro; round trips preserved imports, explicit
versus omitted annotations, both type spellings and native output. Checker-only
controls rejected meaningful results against the fixed void default, mismatched
call arity, void as never, and the retired builtin Unit spelling. An explicitly
declared user alias named Unit remained an ordinary alias, not compatibility support.
Both profiles checked records main and ran main/query with the supplied input:
3/name/mode/limit and cpu plus LF. General trait implementation result inheritance
remains a design witness, not compiler support. This checkpoint is macOS arm64 only;
Linux, x86-64 and native32 checkpoints do not advance.

Earlier macOS arm64 checkpoints are listed below for findings that distinguish
those routes. They did not advance Linux, x86-64 or native32 qualification.
The [coverage catalog](#coverage-and-evidence-navigation) maps retained source
routes. For full command, formatting and fixture observations, see the qualification
notes in Git history (for example, `git show f720a95:docs/conformance.md`).

| Checkpoint | Tests per profile | Distinct evidence or limit |
|---|---:|---|
| `e2e635e` | 965 | Eager Option conversion preserved distinct affine tickets, including borrowed success during unused-error cleanup. An argument trap preserved earlier effects and did not unwind. Deferred consuming callbacks remained unqualified. |
| `6f9487a` | 961 | Option resource reuse, recheckout and detachment with actual once-only cleanup; ordinary assert and unwrap trapped at the checked standard-source location. The checker-only never unwrap added no publication facts. |
| `c2d811a` | 952 | Nested shared/exclusive lookup and inner descriptor exchange; checked rejection of non-displacing long export and suspended-parent reinstallation. No general storage-guard waiver or opaque-family lending. |
| `29e8714` | 948 | Cursor composition across element types, logical zero-sized cleanup, retained referent through descriptor retargeting, and cancellation of unfinished lookup. General nested lending remained unqualified. |
| `9bc0c70` | 932 | Tuple ownership, packing and split composition through actual native calls, including bounds traps and cancelled preparation. Borrowed repeated callable ports retained their known limitations. Earlier `bbac2ef` passed 893 tests per profile and did not include tuples. |

Native Linux used the signed llvm-toolchain-trixie-23 repository at
[apt.llvm.org](https://apt.llvm.org/), clang-23, llvm-23, mlir-23-tools, and
LLVM_BIN_DIR=/usr/lib/llvm-23/bin. Build artifacts were separate from the host Cargo
target. Container evidence does not qualify bare-metal Linux, other distributions/libcs.
Windows/32-bit runtimes are unsupported; other platforms remain unqualified.

During Copy-requirement qualification, native x86-64 LLVM segfaulted in SROA while
building a release float-to-integer case. Three focused runs and one full unchanged-
source gate run then passed. The cause was not isolated; no fallback or weakened
assertion was introduced. Preserve that uncertainty rather than labeling it fixed.

The translated runner reports a missing executable as child exit 127 with empty output,
not a NotFound spawn error. A standalone Rust spawn probe reproduced this outside Vero;
native arm64 returned NotFound and native x86-64 passed the original assertion unchanged.
Translation passed formatting, Clippy, checking/layout, eight native tests, runtime tests,
and records CLI, but failed workspace gates. Historical minimum-Rust tests do not impose
a current compatibility requirement. Do not weaken the assertion to qualify translation.
These checkpoints do not establish readiness for untrusted production workloads.

## Parser performance measurement

Historical MLIR-transition measurements used macOS arm64, Rust 1.99, LLVM 23.1.2,
30 interleaved process runs per input, output to /dev/null. The older Rust-emitted
Vero backend baseline was 928afef; this is not a general Vero-versus-Rust benchmark.

| Input | Rust-emitted Vero median | MLIR/LLVM Vero median |
|---|---:|---:|
| One 1 MiB k=xxx... LF record | 2.58 ms | 2.97 ms |
| 25,000 key=value LF records | 33.6 ms | 34.3 ms |

Runs include startup, reads, parsing, and output syscalls. The MLIR route was about
15% slower in scan-heavy and 2% slower in output-heavy cases. These are historical
workload-specific observations, not current redesigned throughput or zero-cost claims.
New performance conclusions need representative measurements with stated conditions.
