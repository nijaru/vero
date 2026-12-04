# Vero V2 language specification

This specification defines Vero's language contracts. Chapters 1–4 establish
the V2 core and govern its syntax, ownership, data, control, and cleanup wherever
those rules are used across the specification. The [language reference](../language.md)
tracks compiler support. The [constitution](../constitution.md) sets design
priorities, and [conformance](../conformance.md) records verification evidence.

## Semantic invariants

1. **Acquisition preserves identity and authority.** Owning positions copy
   only when the checked context proves `Copy` and move otherwise. Copies
   preserve embedded loans. Unknown generic values support ordinary ownership.
2. **Slots and referents have separate permissions.** `var` permits rebinding.
   `ref T` and `mut T` describe referent access. `p.*` selects one referent.
   Known input types permit bounded borrowing at calls.
3. **Validity and disjointness are separate.** Origins such as `'a` bound
   validity. Access conflicts depend on overlapping storage and retained loans.
   Disjointness must follow from checked places or public split guarantees.
4. **Calls compose through public contracts.** Declared types and bounds,
   published structural facts, and checked transfer summaries determine what a
   caller may do. A summary can distinguish one result discriminant's outcomes.
   Ordinary wrappers can forward outcome and split guarantees.
5. **Cleanup follows lexical exits.** Evaluation protects outgoing values
   before running late-use defers and destroying initialized owners in order.
   Custom `Drop` cannot publish loans into surviving storage. Traps do not unwind.
6. **Failure preserves completed effects.** Typed outcomes, propagation, and
   recovery share one control model. Refusal preserves the actual owner and
   continuing state when the operation promises it. External storage becomes
   reusable only after proven quiescence.
7. **Checking and execution preserve source meaning.** Inference supplies
   justified facts without inventing cloning, lifetime extension, or error
   conversion. Lowering and optimization preserve defined arithmetic, evaluation
   order, and observable cleanup from one checked program.

## Chapters

| Chapter | Contract |
|---|---|
| [1. Syntax and modules](01-syntax-and-modules.md) | Lexing, precedence, declarations, directory modules, root exports, lookup, and prelude |
| [2. Ownership and borrowing](02-ownership-and-borrowing.md) | Copy and move, references, call preparation, regions, origins, bounded checking, and public loan guarantees |
| [3. Data and containers](03-data-and-containers.md) | Aggregates, views, disjoint splits, allocation, and managed storage |
| [4. Control and errors](04-control-and-errors.md) | Matching, loops, propagation, recovery, evaluation order, `defer`, and `Drop` |
| [5. Generics and traits](05-generics-and-traits.md) | Check-once generics, defaults, packs, coherence, lending, derives, and scalar constant functions |
| [6. Callables and erasure](06-callables-and-erasure.md) | Callable types, captures, opaque returns, and dynamic dispatch |
| [7. Numerics and text](07-numerics-and-text.md) | Arithmetic, indices, floating point, bytes, UTF-8, formatting, and I/O |
| [8. Concurrency and compute](08-concurrency-and-compute.md) | Thread access, structured concurrency, target capabilities, memory spaces, and completion |
| [9. Representation and tooling](09-representation-and-tooling.md) | Checked representation, optimization, diagnostics, and interface inspection |

[Standard library APIs and naming conventions](../stdlib.md) belong to the
library reference. The chapters define the language guarantees those APIs use.
