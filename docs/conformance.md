# Verification

Checks provide evidence for the implemented [subset](language.md), not proof
of a complete language or broad platform support.

## Required commands

```sh
cargo fmt --all -- --check
rustfmt --edition=2024 --check src/runtime.rs
cargo test --locked --workspace
cargo test --locked --workspace --release
cargo clippy --locked --workspace --all-targets -- -D warnings
clippy-driver --edition=2024 --test --emit=metadata src/runtime.rs -o /tmp/kero-runtime.rmeta -D warnings
```

The lockfile fixes Rust dependencies. Native tests also need Rust and LLVM 23;
set `LLVM_BIN_DIR` to the LLVM tool directory, or put it on `PATH`. Generated
programs and runtime use optimization level 2 even in the debug test profile.
`tests/runtime.rs` compiles and runs the standalone runtime's own test crate.

## Retained protection

- Lexer/parser tests cover UTF-8 byte spans, boundaries, precedence, braced
  declarations/control flow, reference/operator boundaries, origin headers and
  bounds, separators, and unsupported syntax.
- `tests/checking.rs` exercises real source checking for name/type resolution,
  exhaustive matches, affine transfer, aliasing, view origins and scope escape,
  evaluation-point last use, shadowing, reinitialization, loop joins, disjoint
  fields, shared nominal graphs, and recursive-type rejection. Reference cases
  cover authority, child suspension, descriptor relocation, output elision,
  declared bounds, conservative retention, and ended scope/iteration storage.
  Shared Result cases cover per-variant origins, repeated binder constraints,
  prepared moved wrappers, stored candidates, error-origin escape, loop-stable
  empty-to-borrowed transitions, and invariant arguments through expression wrappers.
  Shared List cases cover insertion, nested components, invariant element origins,
  prepared transfers, element-loan growth conflicts, and temporary-owner stores.
  Nonreturning arguments have no outgoing-store effect. Inferred application
  cases cover repeated-binder equality, all-supplier checks at rigid anchors,
  and later insertion into an anchored application. Deferred outlives cases
  recheck direct and transitive call constraints after later rigid anchoring;
  native execution covers loop-stable ordering without forcing equality.
  Nominal cases check declaration-owned origin scope, explicit field origins,
  argument arity/kind, implied bounds, invariant phantom arguments, constructor
  preparation, and replacement requirements. Later phantom fields and invariant
  reference referents cannot erase earlier supplying borrows when fixing an
  origin to static. Direct projection can retain only
  a long-lived field where an opaque getter must retain a short-lived sibling.
  Unresolved phantom arguments diagnose instead of gaining fabricated holders.
  Self-retaining field stores and whole replacements borrowing a displaced
  owned payload reject before native emission.
- `tests/native.rs` builds the real two-module record parser through the CLI.
  Independent expected outputs cover valid/empty data, malformed and truncated
  records, raw invalid bytes, exact/oversize bounded reads, missing files/arguments,
  non-UTF-8 Unix argument forwarding, typed read/write failures, and CLI exit
  status forwarding.
- Nominal requirement unit tests check transitive nested applications, inactive
  variants, phantom arguments without fabricated loans, and input assumptions
  versus output proofs. Incoming-route metadata tests distinguish outer and
  contained descriptor origins; address tests prevent different variant layouts
  from proving suffix-field disjointness. These foundation tests do not qualify
  borrow-containing references as accepted source.
  Source and native tests separately exercise construction
  and borrowing; metadata tests alone are not execution evidence.
- Layout tests check natural padding, aligned variant payloads, shared type
  aliases without exponential expansion, and oversized target-layout diagnostics.
- Runtime tests exercise aligned contiguous growth, nested owning transfers,
  copyable and zero-sized elements, actual callback cleanup, byte views, argument
  copies, bounded reads, and I/O/trap behavior including broken pipes.
- Native evaluation tests cover left-to-right effects, short-circuiting, UTF-8
  byte literals, field-disjoint mutation, affine returns, typed propagation,
  overwritten views, expression-local last use, owner reinitialization, and
  nonreturning operands/conditions without phantom continuation or invocation,
  owning error payloads through `?`, partially prepared constructors, mixed-layout
  owning lists, owning branch joins, and zero-sized list elements. Reference
  integration covers shared/exclusive getters and child returns, origin-bound
  forwarding, stored shared descriptors, snapshots, referent replacement, and
  parent resumption without referent destruction by descriptor cleanup. Shared
  Result execution covers nested payloads, copying/affine transfer, origin
  shortening after extraction, error propagation, and mutable replacement.
  Inference execution covers canonicalized Result/List arguments, loop-stable
  equality, and standalone descriptor replacement independent of a stored copy.
  Nominal execution covers inferred fields, shared-reference alignment, writable
  callee stores, sibling-preserving replacement, lists of nominal descriptors,
  borrowed/owned payload transfers and cleanup, and annotated phantom values.
- Optimized numeric/bounds probes require defined trap status for arithmetic
  boundaries, invalid indexing/slicing, byte values, and invalid entry status.
- Loader/build tests cover graph deduplication, cycles, reserved aliases, privacy,
  declaration-order-independent type errors,
  checking without a native toolchain, source-overwrite rejection, and
  preservation/cleanup after failed builds, including a tool that fails without
  diagnostic output.

The workload exercises retained owners and early typed-error exits. Bounded
native cleanup tracing also checked nested prepared operands and lexical scope
order through both `?` and `return`. Runtime data-path tests passed Miri for
aligned growth, nested owner transfer, copyable slots, zero-sized callbacks,
byte views, and argument copies. Miri does not interpret the generated MLIR
programs. User-defined finalization APIs do not exist; this is not a general
resource-proof suite.

## Bounded performance comparison

On macOS arm64 with Rust 1.99 and LLVM 23.1.2, optimized native parser binaries
were compared in 30 interleaved process runs per case, with output sent to
`/dev/null`. The retired Rust emitter at `928afef` supplied the baseline:

| Input | Rust-emitted median | MLIR/LLVM median |
|---|---:|---:|
| One 1 MiB `k=xxx…\n` record | 2.58 ms | 2.97 ms |
| 25,000 `key=value\n` records | 33.6 ms | 34.3 ms |

These end-to-end probes include startup, file reads, parsing, and output syscalls;
they are not general throughput claims. The MLIR route is about 15% slower in
the scan-heavy case and 2% in the output-heavy case. Qualification corrected
unoptimized machine-code generation, removed runtime byte-access wrappers, and
retained immutable parameter descriptors without weakening bounds or ownership.
Further optimization needs representative evidence; semantic parity alone does
not establish performance parity.

## CPU qualification

Backend qualification passed full gates and the actual parser CLI on these
routes with LLVM 23.1.2:

| Route | Rust versions | Execution environment |
|---|---|---|
| macOS arm64 | 1.91, 1.99 | Local macOS host |
| Linux arm64 | 1.91, 1.98.1 | Debian 13 container in OrbStack's ARM Linux VM |

Linux tools came from the signed `llvm-toolchain-trixie-23` repository at
[apt.llvm.org](https://apt.llvm.org/), with `clang-23`, `llvm-23`, and
`mlir-23-tools`; `LLVM_BIN_DIR=/usr/lib/llvm-23/bin`. The container mounted source
read-only and kept build artifacts separate from the host's Cargo target.
Subsequent ownership, loan-graph, reference/origin, shared-container, and nominal
application changes have passed fresh macOS debug, release, minimum-Rust, and
strict Clippy gates; Linux and Miri have
not been rerun for those semantic changes. Miri's earlier runtime evidence does
not qualify generated reference code.

A translated Linux x86-64 Debian 13 container also passed formatting, strict
Clippy, checking/layout suites, eight native integration tests, the standalone
runtime suite, and the parser CLI. Debug, release, and Rust 1.91 workspace gates
remain **failed** at the missing-runtime-compiler assertion: the runner returns
child exit 127 with empty output instead of a `NotFound` spawn error. A standalone
Rust `Command::output` probe reproduced that behavior outside Kero; the same
probe returns `NotFound` on native Linux arm64. The assertion remains intact.
This is partial execution evidence, not full x86-64 qualification. Bare-metal
Fedora was not exercised because the desktop SSH endpoint was unreachable.

## Limits

The old prototype tests/corpus were removed with their implementations. Their
parser-only, source-interpreter, independent KIR, and source-shaped native
coverage cannot protect the new checked boundary. No compatibility or legacy
dialect gate remains.

Rust 1.91 remains the declared minimum. Container qualification does not prove
bare-metal, other distributions/libcs, or translated-runner compatibility.
Hardware, source FFI, concurrency, freestanding execution, sanitizer runs, and
sustained fuzzing are not qualified here. Optional proof tools are outside ordinary
validity.
Passing checks do not establish full compiler soundness or readiness for
untrusted production workloads.

Retain tests for independent observable contracts and plausible regressions.
Fixture counts, parity against another Kero executor, private call sequences,
and generated-code snapshots are not acceptance criteria.
