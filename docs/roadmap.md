# Roadmap

This document separates the committed surface from future candidates. The goal is to keep the initial scope small enough to implement while preserving the language bets that make Kero distinct.

## Block syntax decision

Kero uses one block style: **colon + indentation**.

```text
fn parse(path: Str) -> Config!ConfigError using fs: FileSystem:
    using region scratch:
        let data = fs.read(path)?
        let ast = parse(data)?
        lower(ast)
```

Braces were considered and remain the strongest alternative for parser and LSP recovery, but Kero keeps indentation because readable, low-punctuation systems code is a core product goal. The choice is frontend-only: after parsing, indentation and braces lower to the same AST and have no binary or optimization impact.

`end` syntax is rejected: it is more explicit than indentation, but nested `end`s are noisier than either indentation or braces and do not fit Kero's ergonomics as well.

## Committed surface

### Syntax and core types

- colon + indentation blocks; no brace blocks, no `end`
- expression-oriented blocks and functions; trailing expression is the result
- `Never` / `!` bottom type
- `let` immutable bindings and `var` mutable bindings
- `fn` functions and closures
- structs, tuples, enums / ADTs
- exhaustive `match`, guards, or-patterns, destructuring
- `if let`, `is` narrowing
- generics with `[]`; runtime calls with `()`
- associated types in protocols
- `extend Type:` for methods and `extend Type: Protocol` for conformance
- `@derive[Eq, Ord, Hash, Debug, Clone, Default]` fixed compiler-recognized set
- `String` / `Str` / `[Byte]`; `f""` eager strings and `t""` templates
- `T?` as `Optional[T]`
- `T!E` as preferred sugar for `Result[T, E]`

### Ownership and memory

- ownership + borrowing, no tracing GC, no refcounting fallback
- parameters borrowed by default
- `name: mut Type` for exclusive mutable borrows
- `name: owned Type` for ownership transfer
- receiver shorthand: `self`, `self: mut`, `self: owned`
- `consume(x)` for explicit moves
- lifetimes never user-visible
- first-class, non-escaping regions with `using region name:`
- allocation as a tracked capability
- `@no_alloc` compile-time allocation ban
- `defer` and `errdefer`
- `unsafe:` blocks for explicit safety escape hatches

### Errors and effects

- typed recoverable errors via `Result[T, E]` / `T!E`
- postfix `?` propagation for `Result` and `Optional`
- traps for unrecoverable bugs; propagated errors run cleanup
- capability passing via trailing `using` clauses
- `try/catch` only for Mojo interop

### Concurrency

- `async` after parameter list: `fn fetch() async -> T`
- explicit `await`
- structured concurrency with `TaskGroup`
- `async let` sugar
- channels for cross-task communication
- region data cannot cross task/channel boundaries unless cloned or promoted to owned data

### Surface simplification

- UFCS retained: `a.f(b)` == `f(a, b)`
- trailing closures retained
- pipe operator `|>` deferred
- Gleam-style `use` continuations deferred
- no user-defined operators
- no wildcard imports

### Tooling

- integrated CLI: build, run, test, fmt, check, doc
- mandatory formatter with canonical spaces
- stable diagnostic codes and fix-its
- doc tests in `##` comments
- basic package/module system

## Future candidates

These are intentionally deferred.

- pipe operator `|>` if examples show UFCS is insufficient
- `use pattern <- call` continuation sugar for callback-heavy APIs
- region isolation / `sending` to move disconnected region data across concurrency boundaries
- actors and supervision libraries
- effect handlers as an advanced library/runtime feature
- user-defined derives and attribute macros
- richer comptime metaprogramming
- higher-kinded types
- default type parameters and variadic generics
- bit-pattern matching for binary protocols
- typestate via revocable capabilities
- reachability types or other ownership relaxations if they preserve invisible lifetimes
- GPU/kernel type-system features such as typed thread granularity
- refinement/verification-oriented features
- automatic parallelization research
