# kero

A systems language targeting Rust/C-level performance with Python-like readability. Strict ownership with no GC fallback, first-class regions for bulk memory management, typed errors, and structured concurrency. Planned backend path: Mojo → MLIR.

## Design thesis

Kero's core bets are strict ownership with no GC fallback, typed `Result[T, E]` / `T!E` + `?` for recoverable errors, first-class regions for bulk memory management, allocation as a tracked capability, and structured concurrency. The borrow-checker tax that would normally make strict ownership painful is reduced by strong diagnostics and agent-assisted development.

## Start here

**Language spec**
- [Constitution](docs/constitution.md) — identity, principles, bets, tour, influence map
- [Syntax](docs/spec/syntax.md) — bindings, functions, closures, types
- [Memory](docs/spec/memory.md) — ownership, borrows, regions, safety defaults
- [Errors & Effects](docs/spec/errors-and-effects.md) — Result, ?, capability passing
- [Concurrency](docs/spec/concurrency.md) — TaskGroups, channels
- [Roadmap](docs/roadmap.md) — committed surface and future candidates

**Ecosystem**
- [Tooling](docs/ecosystem/tooling.md) — CLI, diagnostics, test runner
- [Modules](docs/ecosystem/modules.md) — packages, imports, visibility, stdlib philosophy

**Implementation**
- [Backend](docs/backend.md) — Mojo pipeline, phases, roadmap

## Current state

These docs are a provisional design set. They separate stable design bets from open questions so the language can evolve without one giant outline drifting out of sync.
