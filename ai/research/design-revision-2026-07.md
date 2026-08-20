---
type: research
description: Cross-language review used for the July 2026 Kero semantic-core revision
status: historical; superseded by the 2026-08-11 language-first resolution
---

# Design Revision: Small Safe Core, Explicit Boundaries

This document records the July prototype baseline. It is not normative for the
current general-program-v0 profile. The 2026-08-11 language-first resolution in
`ai/decisions.md`, `docs/constitution.md`, and `docs/design-review.md`
supersedes its v0 claims about regions, capability syntax, `errdefer`, and
concurrency. Retain the analysis as prior-art evidence only.

## Decision

Historical decision: keep Kero's identity—readable layout syntax, affine
ownership, regions, typed errors, and high-performance intent—while reducing
the then-proposed v0 to a sequential core plus scoped concurrency. Reject features that require readers to reconstruct
hidden contracts from type-directed lookup, runtime behavior, or backend
details.

## What changed

- Regions now run `Drop` before bulk storage release. They are not destructor
  elision.
- `@no_alloc` is a verified closed-world contract. Foreign promises use unsafe
  `@assume_no_alloc` and cannot satisfy a verified caller.
- Borrowed returns have a simple v0 anchor rule; user-defined stored borrow
  fields are deferred.
- `TaskGroup[E]` is the only safe child-task primitive. It has scoped captures,
  `Send`/`Sync` transfer rules, cooperative cancellation, and deterministic
  error selection.
- Capabilities resolve by lexical name. `using` declares requirements; `with`
  provides values. There is no type-based implicit search.
- `fn` type values are non-capturing pointers; captured closures use callable
  values. Protocol conformance has orphan and overlap checks.
- SIMD and kernels are a future explicit hardware layer, distinct from task
  concurrency and backend implementation details.

## Influences and tradeoffs

### Rust

Adopt explicit ownership transfer, `Send`/`Sync`, and trait coherence. The
orphan rule prevents a dependency update from changing which implementation is
selected. Kero rejects visible lifetimes and retains a smaller borrowed-return
surface until inference can prove richer contracts well.

Sources:

- https://doc.rust-lang.org/nomicon/safe-unsafe-meaning.html
- https://doc.rust-lang.org/reference/items/implementations.html
- https://doc.rust-lang.org/stable/core/ops/function/trait.Fn.html

### Zig

Adopt `defer` and `errdefer` as explicit normal-error cleanup. Do not adopt
destructor-skipping regions as the general model: Kero's RAII promise must also
hold for external resources. `@no_alloc` improves on a stylistic allocation
rule by using compiler summaries.

Source: https://ziglang.org/documentation/0.10.0/

### Swift

Adopt the long-term direction of flow-sensitive transfer/disconnection, not its
v0 surface complexity. Swift's region isolation shows that a compiler can allow
safe transfer of disconnected non-sendable values, but it requires substantial
alias and isolation analysis. Kero first ships the simpler `Send`/`Sync` plus
scoped-borrow rule.

Source: https://github.com/swiftlang/swift-evolution/blob/main/proposals/0414-region-based-isolation.md

### Go

Adopt cancellation trees and a clear distinction between request lifetime and
work. Reject untyped, type-searchable context values: Kero capabilities are
named, typed, lexical, and included in public signatures.

Source: https://go.dev/blog/context

### Gleam and Elixir

Gleam reinforces a compact `Result`-oriented surface. Elixir reinforces that
supervision and bounded concurrent streams are valuable, but they belong above
the language's local ownership model. Kero defers supervision and detached
tasks rather than mixing them into ordinary `async`.

Sources:

- https://hexdocs.pm/gleam_stdlib/0.12.0/gleam/result/
- https://hexdocs.pm/elixir/Task.Supervisor.html

### MLIR and Prism

MLIR separates target-independent vector and GPU abstractions from target
lowering. Prism shows that typed execution granularity can make collective GPU
operations modular and safe. Both support a staged hardware design, not adding
GPU concepts to everyday scalar Kero.

Sources:

- https://mlir.llvm.org/docs/Dialects/Vector/
- https://mlir.llvm.org/docs/Dialects/GPU/
- https://arxiv.org/abs/2511.11939

## Rejected alternatives

- General algebraic effects: powerful, but adds continuation/runtime semantics
  before Kero has proved that named lexical capabilities are insufficient.
- Actor-first concurrency: improves some shared-state programs but makes
  isolation and callable signatures central to every program.
- Automatic parallelization as a language promise: valuable research, not a
  predictable systems-performance contract.
- Full Swift-style transfer analysis in v0: more expressive, but too much
  compiler and diagnostic complexity before the simple model is validated.

## Pre-prototype closure audit

The second review did not change Kero's core identity. It closed the contracts
that would otherwise be rediscovered expensively during a prototype:

- a task group's normal error propagation is explicit `join()?`, and an
  `async let` cannot silently discard a child result;
- named-place patterns borrow by default; `consume` is the one visible move
  spelling for destructive matching;
- allocation is either ordinary abort-on-exhaustion or explicit `try_*` with
  `AllocError`;
- floats use IEEE partial comparison and cannot satisfy `Eq`/`Ord`/`Hash`;
  keyed hash maps and ordered maps make security and determinism choices clear;
- text distinguishes bytes, Unicode scalar `Rune`s, and grapheme iteration;
- atomics require named memory order, and volatile MMIO remains unsafe and
  separate from synchronization;
- C exports cannot leak generic, async, capability-dependent, managed, error,
  or unwinding Kero semantics across the ABI boundary;
- comptime is deterministic and resource-bounded rather than ambient host
  scripting.

These additions earned their place because each removes a recurring source of
production ambiguity without becoming a second general-purpose subsystem. The
remaining pre-prototype gates are executable specification tests, not a larger
language surface.
