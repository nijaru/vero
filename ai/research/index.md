# Research

Browsable list of research topics. Each file is comprehensive — one per topic area.

Status: **absorbed** = findings fully integrated into the spec; file preserved as historical context. **active** = still informing ongoing design.

## Active

| Topic | Doc | Key finding |
|-------|-----|-------------|
| Ownership | [ownership.md](ownership.md) | Borrow-by-default model, explicit local access rules, and evidence-gated richer provenance |
| Memory safety and agent ergonomics | [memory-safety.md](memory-safety.md) | Rust/Zig/Fil-C/Mojo tradeoffs and BoundaryML-inspired tooling principles |
| Mojo compiler and interop | [mojo.md](mojo.md) | Mojo 1.0.0 provider baseline, provider-backed user-facing language, semantic-frontend boundary, bootstrap, and direct-MLIR independence path |
| Mojo internals | [mojo-internals.md](mojo-internals.md) | What Kero gets for free (SIMD, struct layout, C ABI, GPU) |
| MoonBit analysis | [moonbit-analysis.md](moonbit-analysis.md) | Tooling patterns, snapshot testing, unified check |
| Toolchain UX | [toolchain-ux.md](toolchain-ux.md) | Language-first priorities grounded in Go, Cargo, uv, Ruff, and ty |
| PL research 2026 | [pl-2026.md](pl-2026.md) | GPU type systems, reachability types, and the Bend2 pre-release design delta |
| Regions deep dive | [regions-deep-dive.md](regions-deep-dive.md) | Spegion, revocable capabilities, reachability types, v1 path |
| Effect handlers | [effect-handlers-deep-dive.md](effect-handlers-deep-dive.md) | Deferred to v1+; capability-passing covers v0 |
| Higher-kinded types | [higher-kinded-types.md](higher-kinded-types.md) | Deferred to v1+; associated types as v0 alternative |
| Compilation scaling | [compilation-scaling.md](compilation-scaling.md) | Single-threaded → incremental → parallel strategy |

## Absorbed (historical)

These files are preserved as context for the investigation that produced the settled spec. Their "Recommendation" sections reflect the decision that was made.

| Topic | Doc | Absorbed into |
|-------|-----|---------------|
| Design revision | [design-revision-2026-07.md](design-revision-2026-07.md) | spec/* and the 2026-08-11 general-v0 language-first resolution |
| String model | [string-model.md](string-model.md) | spec/syntax.md §Strings |
| Async/await | [async-and-await.md](async-and-await.md) | spec/concurrency.md |
| Operator overloading | [operator-overloading.md](operator-overloading.md) | spec/syntax.md §Operator overloading |
| Pattern matching | [pattern-matching.md](pattern-matching.md) | spec/syntax.md §ADTs and pattern matching |
| Type inference | [type-inference.md](type-inference.md) | spec/syntax.md §Type inference |
| Generics | [generics.md](generics.md) | spec/syntax.md §Generics |
| Error composition | [error-composition.md](error-composition.md) | spec/errors-and-effects.md §Error type composition |
| FFI and type mapping | [ffi-and-type-mapping.md](ffi-and-type-mapping.md) | spec/syntax.md §FFI + docs/backend.md §Type mapping |
| Syntax redesign | [syntax-redesign-proposal.md](syntax-redesign-proposal.md) | spec/* (2026-06-25 v0.1 redesign) |
