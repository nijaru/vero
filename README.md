# kero

A systems language targeting Rust/C-level performance with Python-like readability. Strict ownership with no GC fallback, first-class regions for bulk memory management, and typed errors, with structured concurrency as a later language layer. Kero is intended to become a complete, stable user-facing language while initially using Mojo, C, MLIR/LLVM, and platform libraries behind explicit Kero-owned adapters. It begins as a semantic frontend for Mojo/MLIR, then may gain a self-hosted frontend and optional direct MLIR lowering.

## Design thesis

Kero's core bets are strict ownership with no GC fallback, typed `Result[T, E]` / `T!E` + `?` for recoverable errors, first-class regions for bulk memory management, allocation as a tracked capability, and structured concurrency. The borrow-checker tax that would normally make strict ownership painful is reduced by strong diagnostics and agent-assisted development.

Kero is standalone at the user-facing language and toolchain boundary, not
necessarily at the implementation boundary. Ordinary Kero projects should not
require users to write Mojo. Early Kero APIs and standard-library facilities
may be implemented by Mojo, C, MLIR/LLVM, or platform providers behind
versioned adapters that preserve Kero's ownership, failure, allocation, effect,
and compatibility contracts. The first stable product is intentionally a
narrow CPU-oriented core for command-line, parser, data-processing,
compiler/tooling, and systems programs; self-hosting, Mojo-independent
compilation, and broad platform/ecosystem features are later milestones.

## Start here

**Language spec**
- [Constitution](docs/constitution.md) — identity, principles, bets, tour, influence map
- [Syntax](docs/spec/syntax.md) — bindings, functions, closures, types
- [Grammar](docs/grammar.md) — normative tokens, layout, productions, and recovery
- [Memory](docs/spec/memory.md) — ownership, borrows, regions, safety defaults
- [Errors & Effects](docs/spec/errors-and-effects.md) — Result, ?, capability passing
- [Concurrency](docs/spec/concurrency.md) — scoped TaskGroups, cancellation, channels
- [Hardware](docs/spec/hardware.md) — SIMD, data parallelism, device-kernel boundary
- [Roadmap](docs/roadmap.md) — committed surface and future candidates
- [Design review matrix](docs/design-review.md) — cross-language and hardware decisions
- [Conformance](docs/conformance.md) — fixtures, diagnostics, lowering, and bootstrap evidence
- [Examples](examples/README.md) — runnable scalar fixtures and current limits
- [Developer preview release](docs/release.md) — v0.0.1 verification gate and explicit limits

**Ecosystem**
- [Tooling](docs/ecosystem/tooling.md) — CLI, diagnostics, test runner
- [Modules](docs/ecosystem/modules.md) — packages, imports, visibility, stdlib philosophy
- [Standard library scope](docs/ecosystem/stdlib.md) — batteries, compiler subset, and delivery tiers

**Implementation**
- [Compiler and backend](docs/backend.md) — Mojo frontend path, bootstrap, independence, and interop
- [Compiler semantic boundary](docs/compiler-semantics.md) — Kero-owned facts and pass contracts

## Current state

The current reference design is a coherent implementation baseline, not a
design freeze. The project version is `0.0.1`, an unstable developer preview
with no compatibility promise. The v0 grammar and conformance manifest cover
all 145 productions, while ownership/borrow composition, allocator visibility,
and zero-copy iterator design remain active review lanes before a stable-core
freeze. The Mojo-hosted
seed compiler is now source-driven: `kero --version` reports the developer
preview version, `kero check <files>` runs the deterministic
frontend passes, `kero run <files>` executes a zero-argument `main` through the
seed runtime subset, including bounded typed `Result` values, and `kero build <files>` writes a `kero.seed.v0` JSON
artifact. `kero fmt <file>` prints canonical source or writes it with
`--out=<file>`. `kero test <files>` executes bare `test "name":` declarations with
the seed runtime's current assertion and helper-call subset. The run and test
paths are host execution evidence, not native CPU output.
`pixi run selfhost` validates the committed Kero-authored frontend source
boundary through that seed and executes the current stage-45 driver bridge;
this is still a pre-stage-2 gate, not a self-hosting claim.
`pixi run stage2-probe` additionally generates and executes a Mojo program from
the stable Kero source/host overlap, proving Kero-authored normalization and
lexical fact bodies run in a seed-built artifact. The generated program also
accepts a source path and runs those facts over external input; it is still a
probe, not a self-hosted compiler. It additionally emits Kero-authored
declaration names and byte-origin facts for the input.
The default probe preserves runtime/generated parity for the supported source
and fixture subset. Full `compiler/syntax.kero` parity is an explicit deferred
gate: set `KERO_FULL_SOURCE_PARITY=1` when testing it; the current restricted
seed runtime can reach B8114 call-depth exhaustion on that large input.
`pixi run direct-mlir-suite` also lowers twenty-six source-located scalar,
control-flow, direct-call, loop, owned-collection, typed-result, and cleanup-action workloads, including mixed
precedence, simple literal and computed integer bindings, unary integer negation,
integer division/remainder, simple `var` rebinding, explicit `return`,
true/false integer branches, one literal binding used in a branch condition, one
bounded `I32` direct call, one positive-step loop-carried binding, one
positive-step two-value accumulator loop, and one bounded owned `List[I32]`
with explicit allocation, indexed stores/loads, drop, and one explicit
indexed mutation, plus success and error `Result[I32,I32]` propagation with
`?`, including propagation across one typed direct call and explicit owned
collection drops on both normal and error paths, through
MLIR/LLVM/Clang and executes the resulting CPU binaries without invoking the
Mojo compiler.
`pixi run preview-suite` runs the same workloads through both
`kero run` and direct MLIR, derives the native exit expectation from the seed
result, and fails if the two paths disagree. Run `pixi run conformance` to
validate the 109-case manifest before the compiler gates.
These prove the Kero-owned frontend and first direct-backend slice, not full
native language coverage. The next product path is general-program v0 and a
provider-backed beta; self-hosting and direct MLIR remain separate
implementation-independence gates.
