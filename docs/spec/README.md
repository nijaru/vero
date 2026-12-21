# Vero language specification

This is the language the current compiler targets. See the
[guide](../guide/README.md) for runnable introductions and the
[qualification record](../qualification.md) for tested support.
[Design 11](../design/next.md) describes changes under development.

Vero uses mutable value semantics and dependent views. A program can
change an owner in place or lend access to part of it without cloning,
implicit reference counting or a garbage collector. The interface tells
a caller what must stay alive; the caller needn't inspect a private body.

## Semantic invariants

1. **Values have three parameter intents.** Ordinary parameters read,
   `mut` parameters change a place in situ, and `take` parameters acquire
   ownership. Acquisition follows written order. Only structural `Copy`
   duplicates a value implicitly.
2. **Dependent views stay within their sources.** The checker follows
   dependencies through results and aggregates. Live views prevent
   conflicting access and invalidation of backing storage.
3. **Access is direct and scoped.** An accessor can yield a mutable place
   to its caller for one body. A pull loop checks `next()?` at each step.
   The `Each` protocols let a producer lend or transfer one item per visit.
4. **Closures have two storage modes.** Scoped closures can borrow from
   their enclosing code and remain within those dependencies. Owned
   closures carry owned captures and can escape.
5. **Errors are values.** `T ! E` is `Result[T, E]`. The written return
   signature controls success wrapping. `fail` exits a known result.
   `?` forwards the error unchanged or wraps it in a matching `@from` variant.
6. **Cleanup is lexical.** Ordinary exits protect outgoing values and
   run `Drop` and late-use `defer` in reverse registration order. Destruction
   cannot publish loans. Traps abort without unwinding.
7. **Execution preserves access.** Hosted lightweight tasks use ordinary
   functions. Freestanding code supplies its own execution facilities.
   CPU, GPU, and TPU placement checks ownership, thread safety, memory
   spaces, and target capabilities against the same program. Storage stays
   protected until all agents that can access it have stopped.
8. **The trust boundary is explicit.** `unsafe` covers low-level
   obligations outside the checker. `extern "C"` marks the C ABI boundary.
   Lowering preserves the checked program's access and cleanup facts.

## Chapters

Chapters 1–4 define the core contracts for syntax, ownership, data, and
control wherever those rules apply in the specification.

| Chapter | Contract |
| --- | --- |
| [1. Syntax and modules](01-syntax-and-modules.md) | Source layout, precedence, declarations, lookup, and exports |
| [2. Ownership and borrowing](02-ownership-and-borrowing.md) | Parameter intents, dependent views, yielding access, and named regions |
| [3. Data and containers](03-data-and-containers.md) | Aggregates, owners, scoped arenas, pools, tables, and allocation |
| [4. Control and errors](04-control-and-errors.md) | Patterns, scoped iteration, typed errors, and cleanup |
| [5. Generics and traits](05-generics-and-traits.md) | Generic checking, bounds, and interfaces |
| [6. Callables and erasure](06-callables-and-erasure.md) | Callables, captures, opaque results, and dynamic dispatch |
| [7. Numerics and text](07-numerics-and-text.md) | Arithmetic, indices, bytes, UTF-8, and formatting |
| [8. Concurrency and compute](08-concurrency-and-compute.md) | Task scopes, target capabilities, memory spaces, and completion |
| [9. Representation and tooling](09-representation-and-tooling.md) | Checked representation, optimization, diagnostics, and tooling |

[Standard library APIs and conventions](../stdlib.md) describe the library
operations used with these language rules.
