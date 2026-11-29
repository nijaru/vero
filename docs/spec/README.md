# Vero Language Specification

**Status: accepted core language design; not yet implemented or qualified in full.**
[Language reference](../language.md) owns currently implemented compiler behavior. [Constitution](../constitution.md) owns priorities, [roadmap](../roadmap.md) owns delivery order, and [conformance](../conformance.md) owns verification evidence.

## Chapters

| Chapter | Scope |
|---|---|
| [1. Syntax and modules](01-syntax-and-modules.md) | Lexical rules, grammar, precedence, directory modules, visibility, root exports, prelude |
| [2. Ownership and borrowing](02-ownership-and-borrowing.md) | Affine values, `Copy`, `ref T`/`mut T`, implicit reborrowing, reservations, origins, variance, disjoint `region`s |
| [3. Data and containers](03-data-and-containers.md) | Structs, enums, tuples, `Array`, `List`, `Box`, `Slice`, `Shared`/`Weak`/`BorrowCell`, allocation policy |
| [4. Control and errors](04-control-and-errors.md) | Patterns, matching, loops, `Result`/`Option`, `?`, `catch`, named args & `\|>`, cleanup and non-publishing `Drop` |
| [5. Generics and traits](05-generics-and-traits.md) | Check-once generics, defaults, packs, coherent traits, `Iterator`/`Lender`, guarded bounds, closed derives, scalar `const fn` |
| [6. Callables and erasure](06-callables-and-erasure.md) | Closures and captures, `fn`/`mut fn`/`consume fn`, `opaque[...] Trait`, `dyn Trait` and erased callables |
| [7. Numerics and text](07-numerics-and-text.md) | Signed `int`, fixed widths, checked arithmetic, strict FP, ranges, `Bytes`, `Text`/`TextBuilder`, `f"..."`, I/O and `fmt` |
| [8. Concurrency and compute](08-concurrency-and-compute.md) | `Send`/`Share`, `Arc`/`Mutex`/`Atomic`, lexical `scope`/`spawn`, `portable fn`, `kernel[profile] fn`, memory spaces, GPU/TPU compute |
| [9. Representation and tooling](09-representation-and-tooling.md) | One checked program, optimization/effects/storage rules, diagnostics, `vero inspect` and `--api` artifacts |

## Semantic invariants

Bindings, calls, patterns, operators, closures, erasure, iteration, concurrency, compute placement, and cleanup share one semantic model. Every rule in chapters 1–9 preserves these eight invariants:

1. **Acquisition preserves value identity and authority.** Owning positions use one declared-context Copy-or-Move rule. `Copy` duplicates a value without copying referents or erasing loans; transfer preserves embedded dependencies. Unknown `T` is ordinary ownership, never requiring `Copy`, `origin static`, or borrow-freedom.
2. **Binding writability and referent access are independent.** `let`/`var` govern whether a local slot can be rebound; `ref T`/`mut T` govern referent access. Borrowing never confers ownership of a referent.
3. **Conflicting accesses cannot coexist.** Incompatible accesses to overlapping storage or regions are excluded statically. Disjoint fields, declared disjoint `region`s, and checked slice splits may be accessed simultaneously. Origins express validity, not disjointness.
4. **Initialization and cleanup follow actual control paths.** No read or move observes an absent component. Normal exits protect outgoing values and run deterministic cleanup of remaining initialized owners exactly once in specified order. `Drop` cannot publish loan-bearing values into surviving storage. Traps do not unwind.
5. **Public interfaces govern abstraction.** Calls, generic bodies, trait impls, and dynamic dispatch check once against declared contracts and published structural properties (`Copy`, variance, `Send`, `Share`), never private bodies or favorable concrete substitutions.
6. **Inference resolves facts; it never invents a repair policy.** Bindings and closures each have one checked contract. Inference never inserts deep clones, boxing, lifetime extension, error conversion, or a fallback capture mode to escape an ownership conflict.
7. **Evaluation and failure have stable meaning.** Operands evaluate once in specified order. Interrupted call preparation cancels abandoned reservations without rolling back completed effects. `Drop` alone never certifies flush, close, commit, or external completion.
8. **Quiescence precedes storage reuse.** Across threads, FFI, and accelerators, whoever can still access memory must own its backing or hold a loan protected until proven quiescence. Optimization and build mode preserve source acceptance, defined arithmetic, evaluation order, and observable cleanup.

## Summary of core policies

| Area | Selected policy |
|---|---|
| Values and references | Affine by default; structural `@derive(Copy)`; one canonical first-class reference syntax `x: ref T` and `x: mut T` |
| Borrowing ergonomics | Bounded shared-input borrowing (`f(data)`); call-only implicit exclusive reborrowing for `mut T` places (`f(p)`); explicit `mut x` for owned storage; explicit `move p` to transfer |
| Partial-self access | Pairwise-disjoint named `region`s declared on structs (`mut(input) Self`, `ref(accounting) Self`) plus ordinary split-part helpers for traits |
| Allocation | Hosted conveniences (`List.push`, `Box.new`, `Text.from_view`, `f"..."`, `Clone`) abort on OOM; explicit `try_*` and `TryClone` return typed refusal preserving actual uninserted owners |
| Failure | `Result`-first with explicit `?` (no implicit `From`), `.Case` contextual constructors, and lexical `catch`; no throwing-function channel |
| Cleanup | Deterministic lexical cleanup; non-publishing `Drop` (pool returns use explicit `release()` / `with_lease` + `@must_use`); explicit `flush`/`close` |
| Abstraction | Check-once generics, coherent traits, associated types + origin-indexed families (`Lender`), `opaque[...] Trait`, first-class `dyn Trait` & erased callables, closed `@derive(Copy, Clone, Equal, Order, Hash, Debug)` |
| Concurrency & compute | Structural `Send`/`Share`; lexical `scope`/`spawn`; `portable fn` & `kernel[profile] fn` capability ceilings; explicit memory spaces (`Host`, `Device`, `Workgroup`, `Local`) and quiescence-tracked submission |
| Numerics & text | Signed `int` for counts/indices; checked overflow in every build mode; strict IEEE FP; explicit wrapping/saturating/relaxed policies; `Bytes` distinct from validated UTF-8 `Text` |
| Modules & tooling | Directory-owned modules, build-declared root export boundaries, `vero inspect` and versioned `--api` interface artifacts |
