---
type: Architecture
description: Doc map, open tasks, and implementation plan
---

# Architecture

## Doc map

| Area | Doc | Notes |
|------|-----|-------|
| Constitution | [docs/constitution.md](../docs/constitution.md) | Identity, principles, bets, tour, influence map |
| Syntax | [docs/spec/syntax.md](../docs/spec/syntax.md) | Bindings, functions, closures, types, formatting |
| Memory | [docs/spec/memory.md](../docs/spec/memory.md) | Ownership, borrows, fixed arrays, owning allocation, safety defaults |
| Errors & Effects | [docs/spec/errors-and-effects.md](../docs/spec/errors-and-effects.md) | `Result`, `?`, cleanup, allocation summaries, provider boundary |
| Concurrency | [docs/spec/concurrency.md](../docs/spec/concurrency.md) | Later-profile TaskGroups, channels, and structured concurrency |
| Hardware | [docs/spec/hardware.md](../docs/spec/hardware.md) | Later-profile SIMD, data parallelism, and kernels |
| Design review | [docs/design-review.md](../docs/design-review.md) | Feature scorecard, cross-language evidence, and proof gates |
| Backend | [docs/backend.md](../docs/backend.md) | Backend-neutral IR, interop, target contract, phases |
| Tooling | [docs/ecosystem/tooling.md](../docs/ecosystem/tooling.md) | CLI, formatter, linter, diagnostics, test runner |
| Modules | [docs/ecosystem/modules.md](../docs/ecosystem/modules.md) | Directory = Module, visibility, imports, stdlib philosophy |

## Research

The complete topic inventory and absorbed-history status live in
[research/index.md](research/index.md). The entries below are the high-signal
architecture dependencies; they are not a second, partial research index.

| Topic | Doc | Key finding |
|-------|-----|-------------|
| Design revision | [research/design-revision-2026-07.md](research/design-revision-2026-07.md) | Historical July baseline; superseded by the 2026-08-11 language-first resolution |
| Ownership | [research/ownership.md](research/ownership.md) | Borrow-by-default model, Morphic inference as reference |
| MoonBit | [research/moonbit-analysis.md](research/moonbit-analysis.md) | Tooling patterns, snapshot testing, unified check |
| PL research | [research/pl-2026.md](research/pl-2026.md) | GPU type systems, reachability types, emerging languages |
| Memory safety | [research/memory-safety.md](research/memory-safety.md) | Static ownership, runtime hardening, unsafe boundaries, and backend preservation |
| Mojo interop | [research/mojo.md](research/mojo.md) | Mojo-hosted bootstrap, provider-backed user-facing language, MLIR seam, and independence gate |

## Implementation plan

Language refinement precedes further implementation widening. The normative
general-program-v0 profile is single-threaded and excludes source capabilities,
regions, provider syntax, exceptions, contextual list allocation, and later
concurrency/dynamic/FFI/hardware domains. The current prototype parser and
execution paths are migration inputs, not semantic authority.

After the specification-alignment gate, the frontend must lower each supported
program once into validated Kero-owned typed KIR. KIR is the target-independent
semantic convergence point for `run`, test bodies, the interpreter, native MLIR
adapters, and future generated/self-hosted frontends; it is not a duplicate
target optimizer or SSA stack. The active sequence in [PLAN.md](PLAN.md) starts
with `kero-h6r0` profile enforcement, `kero-sh7j`/`kero-cer2` source migration,
then `kero-l2qm`/`kero-m6h8` plus `kero-6rl3` replacement of parallel runtime,
test, and backend source scanners before widening general semantics. Serialized
KIR uses the canonical `kero.kir.v0` envelope and SHA-256 domain-separated
digest defined in `docs/compiler-semantics.md`.

Kero is standalone at the user-facing language/toolchain boundary before it is
implementation-independent. Ordinary programs should use Kero APIs and
providers without writing Mojo, while the compiler and standard library may
remain Mojo-backed behind versioned adapters. The first stable product is a
narrow CPU-oriented core; self-hosting and direct-MLIR independence are later
gates. Mojo is therefore an active early provider and ecosystem boundary, not
merely a temporary implementation to discard after the first prototype.

The implementation contract is split by authority:

- `docs/constitution.md` and `docs/grammar.md` define the portable v0 profile,
  parser catalog, and unavailable forms;
- `docs/spec/` defines source semantics;
- `docs/conformance.md` defines profile-aware fixtures, diagnostics, KIR parity,
  backend evidence, and bootstrap checks;
- `docs/compiler-semantics.md` defines Kero-owned facts, canonical KIR, and pass
  invariants;
- `docs/backend.md` defines provider integration and later implementation
  independence.

The current executable KIR path covers scalar values, a three-block integer
branch, computed integer locals represented by real KIR operations, a bounded
direct call, one- or two-value loop-carried control flow, and one-block owned
`List[I32]` storage. Multi-value jump edges and collection ownership are
validated and consumed by both the interpreter and native MLIR adapter; the
collection adapter uses explicit static memrefs, affine indexed accesses, and
`memref.dealloc`; one explicit indexed mutation reuses the validated `store`
operation. The first typed-failure slice extends the same KIR with an
explicit `Result[I32,I32]` tag/payload pair and `result_ok`/`result_err`,
`result_tag`, `result_value`, and `result_error` operations. `?` lowers to a
three-block normal branch, including one typed direct call, and native MLIR
returns `(i32, i1)`. The bounded cleanup slice now allows one entry allocation
with stores and one explicit `drop` in each terminal Result successor; the KIR
validator checks that exact path shape and native MLIR emits both
`memref.dealloc` edges. A bounded top-level source schedule adds one
`defer collection.drop()` and the fixed non-fallible `errdefer rollback()`
action. The cleanup analyzer supplies source order, KIR emits path-local
`drop`/`cleanup` operations in LIFO order, the interpreter records the executed
schedule, and native MLIR emits a path-local action-call marker.

This remains historical developer-preview evidence. Ordinary `run`, `test`,
and native build paths still reparse or rewrite source and therefore do not yet
satisfy the canonical-KIR contract. Bare literals in owned-list workloads and
the bounded `errdefer` marker also reflect superseded preview syntax.

The architecture is intentionally paused after the language-alignment gate;
no implementation widening is requested in the current session. When work
resumes, first migrate the profile, explicit list constructors, stored-field
rule, and cleanup surface; then make run/test/native consume one
frontend-produced KIR digest. Only after that gate should general KIR semantics,
provider-backed stdlib APIs, modules, and locked project builds widen.
Generated-stage parity and full self-hosting remain later
implementation-independence work.
