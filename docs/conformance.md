# Verification

This document owns verification commands, test-evidence navigation, and platform
checkpoints for the committed [implemented subset](language.md). Tests and
uncommitted drafts are not feature declarations. Passing checks is not a
soundness proof, a stability milestone, or qualification of another platform.

## Required commands

Use the latest stable Rust selected by `rust-toolchain.toml`. Update it before
qualification; older-Rust compatibility is not maintained.

```sh
rustup update stable
cargo fmt --all -- --check
rustfmt --edition=2024 --check src/runtime.rs
cargo test --locked --workspace
cargo test --locked --workspace --release
cargo clippy --locked --workspace --all-targets -- -D warnings
clippy-driver --edition=2024 --test --emit=metadata src/runtime.rs -o /tmp/vero-runtime.rmeta -D warnings
```

Native tests need Rust and LLVM 23. Set `LLVM_BIN_DIR` to the LLVM tool directory,
or put it on `PATH`. Generated programs and the runtime use optimization level 2
in both debug and release test profiles. `src/runtime.rs` is embedded standalone
source: workspace formatting and Clippy do not replace its separate checks.
`tests/runtime.rs` compiles and executes its allocator and I/O tests.

Exercise the actual records CLI:

```sh
cargo run --locked -- check examples/records/main.vro
cargo run --locked -- run examples/records/main.vro -- examples/records/input.txt
cargo run --locked -- run examples/records/query.vro -- examples/records/input.txt mode
```

The supplied input must exit zero and print `3`, `name`, `mode`, and `limit`,
each on its own line. The query must exit zero and print `cpu` followed by LF.
[The example guide](../examples/README.md) defines lookup, malformed input,
bounded reads, and failure statuses. Use independently specified results,
not current compiler output, for new native expectations.

Documentation-only changes need link/anchor checks and review against their
maintained owners. Run source checking or the real CLI for changed runnable
examples; changing a semantic claim requires the affected semantic gates.

## Coverage and evidence navigation

The table locates distinct protection without duplicating the test bodies or
maintaining a second language specification. Source acceptance, checked-metadata
assertions, standalone runtime tests, and native execution answer different
questions. A checker-only negative case is not unsafe native execution. Full
workspace/platform checkpoints below supersede older per-feature delivery notes.

| Contract or risk | Evidence owner | Distinct protection |
|---|---|---|
| Syntax and formatting | Unit tests in `src/lexer.rs`, `src/parser.rs`; `tests/format.rs`, `tests/branching.rs` | Byte spans, maximal munch, postfix/prefix precedence, multiline header boundaries, semicolon versus tail values, `else if`, final wildcard coverage, invalid/impossible arms, comments, idempotence, and actual CLI file replacement |
| Type/access checking and local inference | `tests/checking.rs`, `tests/inference.rs`, `tests/native.rs` | Privacy, public-interface visibility, one type per binding, later List/Result/numeric constraints, conflicting or unresolved holes, initialization, shadowing, scope escape, structural reachability, and loop fixed points |
| Acquisition and assignment | `tests/acquisition.rs`, `tests/assignment.rs` | Signature-directed transfer/reborrow, readonly clamps, borrowed-storage extraction, suspended parents, RHS-first assignment, retained prepared operands, skipped targets, and displaced cleanup |
| Methods, origins, and applications | `tests/methods.rs`, `tests/origin_methods.rs`, `tests/checking.rs` | Defining-module ownership, collisions/privacy, separate implementation/member vectors, explicit named versus inferred elided origins, invariant applications, phantom bounds, all suppliers, and original caller slots |
| Generic aliases and nominal DATA | `tests/generic_aliases.rs`, `tests/generic_data.rs` | Rigid mixed binders, Copy/type-outlives requirements, erased/phantom obligations, local inference, forward classification, actual Copy/Drop/MustUse/Never properties, concrete layouts, hidden recursion rejection, size preflight, and shared-DAG scaling |
| Generic function templates and instances | `tests/generic_functions.rs`; unit tests in `src/check/headers/`, `src/check/body/effects/`, `src/ir/instances/` | Unused bodies, frozen Passing/adjustment, mixed-call inference, checked validity versus unproved static/erased bounds, suspension/readonly transport, same-T routes and original slots, unknown cleanup rejection, finite recursive instances, concrete widths, and transferred custom Drop |
| Patterns and branching | `tests/patterns.rs`, `tests/branching.rs` | Complete nested patterns, duplicate bindings, field privacy, anonymous/remainder lifetime and cleanup, consuming custom-Drop restrictions, whole-value catchall discard, impossible-arm isolation, and normal/early-error ordering |
| Borrowing, DATA, and authority | Unit tests in `src/check/authority/`, `src/check/body/`, `src/ir/borrowing.rs`, `src/ir/incoming.rs`, `src/ir/presence.rs`; `tests/checking.rs`, `tests/native.rs` | Retention is not DATA or permission; missing/ghost/recursive suppliers cannot bootstrap guarantees; origin/access roles remain separate; joins, repeated invocations, and loops do not manufacture peer independence |
| Finite exclusive payloads and caller-slot effects | `tests/exclusive_payloads.rs`, `tests/referenced_payloads.rs`, `tests/exclusive_drop.rs` | Guarded presence, ancestor validity, readonly routes, original slots after pointer rebinding, displaced children, prepared reservations, finite owner choices, continuing peers, suspended cleanup, and post-hook slot mutations |
| Initialized exchange | `tests/exchange.rs` | Nonoverlapping initialized places, invariant origins, retained prepared DATA, descriptor relocation without new entitlement, late pointer rebinding, and no exchange after a terminal operand |
| Cleanup and custom Drop | `tests/drop.rs`, `tests/borrowed_drop.rs`, `tests/exclusive_drop.rs`, `tests/referenced_payloads.rs`, `tests/branching.rs` | Hook-before-child traversal, post-hook contents/tags, conditional payload alternatives, reverse lexical/parameter order, ascending elements, temporary preparations, early errors/jumps, no trap unwind, and hosted context in callbacks |
| Recursive owned data | `tests/recursive.rs`; layout/inhabitation unit tests | Finite List-indirected owned layouts, mutual records/enums, transfer and destructor order; infinite inline layout and recursive borrowed schemas reject |
| Collections and allocation | `tests/collections.rs`, `tests/allocation.rs`, `tests/runtime.rs` | U8 elements/U64 counts, high-bit bounds, aligned/nested growth, zero-sized logical counts, allocation-free empty construction/copy/append, failure-preserving Bytes reservation, payload/metadata refusal, and allocation-free promised insertions |
| Bytes and validated text | `tests/static_views.rs`, `tests/text_validation.rs`, `tests/slicing.rs`, `tests/text.rs` | Strict UTF-8, byte-relative offsets, boundary/bounds precedence, retained source loans, private Text representation, same-storage conversions, invalid-owner recovery, explicit copies, and nonaliasing append |
| Integer and floating semantics | `tests/integers.rs`, `tests/floats.rs`, `tests/float_conversions.rs`, `tests/checking.rs` | All widths/formats, mathematical literal selection, unsigned negation including zero, checked/wrapping/saturating/fallible policies, independent shift-count types, exact/truncating range precedence, direct rounding, signed zero/NaN/subnormals, and fused versus unfused operations |
| Records workload and composition | `tests/records.rs`; `examples/records/` | Independent grammar/lookup reference, key/value offsets, duplicate/empty/missing values, generic entries, stored borrowing, temporary search-key independence, retained-owner rejection, input recovery/re-parsing, current same-list staging friction, file limits, and typed I/O failures |
| I/O, entry, traps, and installation | `tests/io.rs`, `tests/entry.rs`, `tests/traps.rs`, `tests/native.rs` | Unix argument bytes, U64 limits/indexes, bounded reads, invalid/broken stdout, closed application errors, canonical reporting, source-located traps without source files, failed-tool status, source protection, and atomic output installation |

Numeric execution cases use Rust fixed-width arithmetic or independent
mathematical bounds as references. Runtime-derived operands protect against
qualification relying solely on folded constants. Floating tests distinguish
format-selected rounding from an incorrectly introduced wider intermediate;
NaN payload portability is not promised.

Presence tests distinguish mutually exclusive variants from coexisting collection
members and known emptiness from unknown contents. Empty or inactive roles create
no physical descriptor, address, or permission. Finite recursive proof publication
uses grounded inputs; retention summaries alone cannot repair missing DATA,
entitlement, lineage, or disjointness. Implementation rationale belongs in
[compiler architecture](compiler-semantics.md), not this evidence catalog.

### Material gaps

- Generic function checking and native instances are qualified within the
  [delivered limits](language.md#generic-functions), not complete symbolic family
  semantics. Unknown non-Copy cleanup, Variant/Element output lineage, and
  changing-source family alternatives remain unsupported. Other incomplete
  contracts are listed in the [language reference](language.md#accepted-core-work-not-yet-implemented),
  with accepted intent in the core design.
- Exclusive collection-element identities/multiplicity and recursive borrowed
  schemas remain restricted. General across-statement owner-selection correlation
  and repeated-site loop precision remain conservative. Deep-stack limits and
  physically enormous collections are not qualified.
- Allocation refusal is injected into standalone Rust allocator tests. Native
  capacity-error conversion and cleanup are exercised; native fault-injected
  `OutOfMemory` conversion is not. Fallible List/Text growth and explicit resource
  completion are not delivered. OS termination is not recoverable allocation
  refusal.
- Printing can fail after partial output or after writing all bytes but failing
  to flush. It reports no retry offset; successful prefix emission is not undone.
  Progress-bearing writers remain accepted future work.
- Earlier Miri runs exercised runtime aligned growth, nested owner transfer, Copy
  slots, zero-sized callbacks, views, and argument copies. Miri does not execute
  generated MLIR programs or qualify generated reference code, and was not rerun
  for the current checkpoints. Sanitizers and sustained fuzzing are unqualified.

## Platform evidence

Checkpoints describe frozen committed source, not whatever happens to be in a
working tree. All required debug/release, formatting, strict workspace/standalone
runtime Clippy, and applicable records CLI gates passed without skips at each
native checkpoint below, including generic template checking and native instances.
The expanded query/composition workload at `6ce0209` passed on macOS and Linux
arm64. Native x86-64 remains at its earlier checkpoint: the desktop SSH connection
timed out during this qualification, so the expanded workload was not rerun there.

| Route | Source checkpoint | Rust / LLVM | Evidence |
|---|---|---|---|
| macOS arm64 | `6ce0209` | Stable 1.99 / 23.1.3 | Full required gates, parser/query CLIs, and composed records cases |
| Linux arm64 | `6ce0209` | Stable 1.99 / 23.1.2 | Full required gates and parser/query CLIs in Debian 13 on OrbStack's ARM Linux VM |
| Native Linux x86-64 | `5b706fb` | Stable 1.99 / 23.1.2 | Full required gates and records CLI in Debian 13 under Podman on Fedora 44 x86-64 |
| Translated Linux x86-64 | Historical backend subset | 1.91 and baseline toolchain | Partial execution; workspace gates fail at the missing-runtime-compiler assertion |

The native Linux routes used the signed `llvm-toolchain-trixie-23` repository at
[apt.llvm.org](https://apt.llvm.org/), with `clang-23`, `llvm-23`, and
`mlir-23-tools`, and `LLVM_BIN_DIR=/usr/lib/llvm-23/bin`. Qualified runs used frozen source with
build artifacts separate from the host Cargo target. Container evidence does not
qualify bare-metal Linux, other distributions, or other libcs. Windows and 32-bit
runtimes are unsupported; other platforms remain unqualified.

During Copy-requirement qualification, native x86-64's LLVM optimizer segfaulted
in SROA while building a release float-to-integer case. Three focused runs and a
complete unchanged-source gate run then passed. The cause was not isolated; no
execution fallback or weakened assertion was introduced.

The translated x86-64 runner reports a missing executable as child exit 127 with
empty output rather than a `NotFound` spawn error. A standalone Rust process-spawn
probe reproduced this outside Vero; native Linux arm64 returned `NotFound`, and
native x86-64 passed the original assertion unchanged. The translated runner
passed formatting, Clippy, checking/layout suites, eight native tests, runtime
tests, and the records CLI, but failed workspace gates. Historical minimum-Rust
runs are not a current compatibility requirement. Do not weaken the assertion to
qualify that runner.

These checks do not establish readiness for untrusted production workloads.

## Parser performance measurement

At the MLIR backend transition, optimized parser binaries were compared on macOS
arm64 with Rust 1.99 and LLVM 23.1.2. Each case used 30 interleaved process runs,
with output sent to `/dev/null`. The Rust-emitted baseline was commit `928afef`.

| Input | Rust-emitted median | MLIR/LLVM median |
|---|---:|---:|
| One 1 MiB `k=xxx…\n` record | 2.58 ms | 2.97 ms |
| 25,000 `key=value\n` records | 33.6 ms | 34.3 ms |

These measurements include startup, reads, parsing, and output syscalls. The
MLIR route was about 15% slower in the scan-heavy case and 2% slower in the
output-heavy case. They are historical, workload-specific measurements, not
current general-throughput claims. Further performance claims need new
representative comparisons.
