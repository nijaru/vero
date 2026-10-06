# Verification

Checks provide evidence for the implemented [subset](language.md), not proof
of a complete language or broad platform support.

## Required commands

```sh
cargo fmt --all -- --check
cargo test --locked --workspace
cargo test --locked --workspace --release
cargo clippy --locked --workspace --all-targets -- -D warnings
```

The lockfile fixes Rust dependencies. Native tests also need the host's
`rustc` and linker. Generated programs use optimization level 2 even when
the compiler test harness runs in the debug profile.

## Retained protection

- Lexer/parser tests cover UTF-8 byte spans, boundaries, precedence, braced
  declarations/control flow, separators, and unsupported syntax.
- `tests/checking.rs` exercises real source checking for name/type resolution,
  exhaustive matches, affine transfer, aliasing, view origins and scope escape,
  evaluation-point last use, shadowing, reinitialization, loop joins, disjoint
  fields, shared nominal graphs, and recursive-type rejection.
- `tests/native.rs` builds the real two-module record parser through the CLI.
  Independent expected outputs cover valid/empty data, malformed and truncated
  records, raw invalid bytes, exact/oversize bounded reads, missing files/arguments,
  non-UTF-8 Unix argument forwarding, typed read/write failures, and CLI exit
  status forwarding.
- Native evaluation tests cover left-to-right effects, short-circuiting, UTF-8
  byte literals, field-disjoint mutation, affine returns, typed propagation,
  overwritten views, expression-local last use, owner reinitialization, and
  nonreturning operands/conditions without phantom continuation or invocation.
- Optimized numeric/bounds probes require defined trap status for arithmetic
  boundaries, invalid indexing/slicing, byte values, and invalid entry status.
- Loader/build tests cover graph deduplication, cycles, reserved aliases, privacy,
  declaration-order-independent type errors,
  checking without a native toolchain, source-overwrite rejection, and
  preservation/cleanup after failed builds.

The workload exercises retained owners and early typed-error exits. It does not
instrument destruction order or qualify user-defined resource finalization;
those APIs do not exist yet. Native RAII is inspected implementation evidence,
not a general resource-proof suite.

## Limits

The old prototype tests/corpus were removed with their implementations. Their
parser-only, source-interpreter, independent KIR, and source-shaped native
coverage cannot protect the new checked boundary. No compatibility or legacy
dialect gate remains.

Local macOS arm64 tests pass with Rust 1.91 (the declared minimum) and 1.99.
Only this native target has been exercised. Linux, hardware,
FFI, concurrency, freestanding execution, sanitizer runs, and sustained fuzzing
are not qualified here. Optional proof tools are outside ordinary validity.
Passing checks do not establish full compiler soundness or readiness for
untrusted production workloads.

Retain tests for independent observable contracts and plausible regressions.
Fixture counts, parity against another Kero executor, private call sequences,
and generated-code snapshots are not acceptance criteria.
