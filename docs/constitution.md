# Language Constitution

## Purpose

This document is kero's identity: what the language is for, what it prioritizes, the design bets that remain stable, and how it positions itself in the landscape. The spec (syntax.md, memory.md, errors-and-effects.md, concurrency.md) defines *what*; this document defines *why*.

## Core vision

Build a new frontend language with its own syntax, semantics, tooling, and user model, while potentially targeting a Mojo/MLIR-style backend for performance portability, GPU support, SIMD, parallelism, and heterogeneous compilation.

It is a new language with independent design priorities centered on DX, safety, research ergonomics, performance, and tooling.

## Language identity

The language is intended to be:

- low-level and high-performance
- memory-safe by default
- free of tracing GC
- ergonomic and readable
- human-first, with agent-friendliness as a secondary goal
- suitable for research, systems work, compilers, runtime work, ML/accelerators, and high-performance prototyping
- visually closer to Python/Ruby/Go than C/C++

At a high level it is:

- statically compiled
- indentation-first
- ownership-based
- region-aware
- ADT-oriented
- structured-concurrency-first
- packaged as a coherent product, not just a compiler

## Design goals

1. Readable surface syntax
   - indentation-first
   - minimal punctuation
   - not C/C++-like
   - influenced by Python/Ruby/Go readability
2. Memory safety without tracing GC
   - ownership + borrowing
   - deterministic destruction
   - move semantics for resource types
   - good compiler support to reduce annotation burden
3. Low-level capability
   - raw pointers / unsafe blocks
   - explicit allocators when needed
   - SIMD / parallel / GPU / FFI support
   - predictable performance
4. Research-friendly ergonomics
   - compact syntax
   - easy experimentation
   - clear data modeling via ADTs
   - first-class regions/arenas for bulk lifetimes
   - strong REPL/notebook/tooling support eventually
5. Best-in-class tooling
   - one integrated CLI
   - formatter, linter, test runner, package manager, docs, language server
   - strong diagnostics and fix-it suggestions
6. Human-first, agent-considerate
   - humans are the primary design target
   - agents are secondary, but their presence influences design decisions
   - canonical formatting and low ambiguity matter
   - strict ownership is justified by agent-assisted development absorbing the borrow-checker tax that would otherwise fall on humans

## Core programming model

The language is multi-paradigm, but defaults to:

- immutable-by-default bindings
- explicit mutability
- ownership for resource values
- protocol/trait-based abstraction rather than heavy OOP inheritance
- ADTs + pattern matching for modeling
- typed error handling
- structured concurrency

## Tour by example

### Bindings and functions (expression-oriented)

```text
let config = load_config()
var buffer = List[Byte].with_capacity(4096)

fn dot(a: List[F32], b: List[F32]) -> F32:
    assert a.len == b.len
    var sum = 0.0
    for i in 0..a.len:
        sum += a[i] * b[i]
    sum
```

### Algebraic data types and matching

```text
enum Expr:
    Int(value: I64)
    Add(left: Expr, right: Expr)
    Name(text: Str)

let result = match expr:
    Int(v) => v
    Add(a, b) => eval(a) + eval(b)
    Name(n) => lookup(n)
```

### Regions and ambient allocation

```text
using region scratch:
    let ast = parse(source)   # allocates into scratch
    let ir = lower(ast)
    optimize(ir)
# everything in scratch released here
```

### Capabilities via `using`

```text
fn write(path: Str, data: [Byte]) -> ()!IoError
    using fs: FileSystem:
    fs.write(path, data)?
    Ok(())
```

### Async and concurrency

```text
fn serve(listener: Listener) async -> ()!NetError:
    async with TaskGroup() as group:
        while true:
            let conn = await listener.accept()?
            group.spawn(fn():
                handle_connection(conn)?
            )
```

## Hard design bets

See the spec docs for the full exposition of each bet. This section lists what is fixed. See [roadmap.md](roadmap.md) for the committed/future split.

### Foundational (performance, safety, identity)

- readable indentation-first syntax
- fully **expression-oriented**: a function body evaluates to its last expression; `return` is an early-exit operator only
- `Never` (`!`) bottom type, required for expression-oriented typing
- `let` / `var` bindings
- `name: mut Type` for mutable parameters, `name: owned Type` for consumption, receiver shorthand (`self`, `self: mut`, `self: owned`), `consume(x)` for explicit move
- `borrow` by default for function parameters
- call sites need no ownership annotation (declaration carries intent)
- **lifetimes are never user-visible** — inference or error; there is no `'a` syntax
- ownership + borrows
- ordinary mutation is not an effect
- typed `Result` / `Optional` (spelled `T!E` and `T?`); `?` propagates both
- first-class regions/arenas; a `using region` block is the ambient allocator
- **allocation is a tracked capability** — `@no_alloc` makes allocation a compile error
- non-escaping regions
- structured concurrency (TaskGroups, `async let`, channels)
- no tracing GC, no refcounting fallback

### Capabilities and effects

- `async` after the parameter list: `fn foo() async -> T`
- `unsafe` blocks disable the borrow checker for the whole block
- side effects via implicit context parameters in a trailing `using` clause (Odin/Scala 3/Kotlin model)
- effect handlers deferred to v1+
- `extern "C"` for FFI, `RawPtr[T]` for FFI pointers
- `String` not FFI-safe — use `Str` or `[Byte]` at the boundary

### Types and generics

- no implicit type coercions — explicit casts required at all call sites
- `comptime` modifier for compile-time constructs; `@derive[...]` built on comptime reflection
- `@` attributes are a fixed compiler-recognized set (no user-defined attribute macros)
- protocols do not assume `Copy` or implicit destructibility — must opt in explicitly
- `[]` for generics (compile-time parameters), `()` for runtime arguments
- `where` clauses for complex trait bounds
- associated types in protocols (`type Element`); higher-kinded types deferred to v1+
- `extend Type: Protocol` for conformance; `extend Type:` to add methods
- `@derive[Eq, Ord, Hash, Debug, Clone, Default]` for boilerplate elimination

### Surface and syntax

- safety defaults on: non-null pointers, bounds checking (CPU), no negative indexing
- integer overflow traps in debug, wraps in release; explicit `.wrapping_*`/`.checked_*`/`.saturating_*`
- traps abort (no cleanup guarantee); propagated errors (`?`, `return Err`) run `defer`/`errdefer`/`drop`
- `{}` for data assembly, `()` for execution (closures never use braces)
- `()` is the unit type; `Void` is a readable alias; `Ok(())`
- PascalCase for all types (including primitives like `I32`, `Bool`)
- snake_case for functions, variables, fields; SCREAMING_SNAKE for constants
- `..` for exclusive ranges, `..=` for inclusive ranges
- `self` in protocols follows same rules as function parameters (borrowed by default)
- struct fields public by default, `priv` for private
- protocol inheritance via `protocol A: B, C`
- type aliases via `type X = Y`
- `Box[T]` for heap allocation, `Span[T]` for borrowed views
- `-> ()` (or `-> Void`) may be omitted on functions with no return value
- `defer` (LIFO cleanup) and `errdefer` (error-path-only cleanup)
- `as` for safe widening casts, `.cast()` for lossy (traps), `.try_cast()` for fallible (Optional)
- `is` operator for type/variant checking with flow-sensitive narrowing
- `if let` for refutable binding with narrowing
- operator precedence follows standard math (no custom precedence)
- `&&` and `||` short-circuit, not overloadable
- `?.` for optional chaining, `??` for null coalescing
- UFCS: `a.f(b)` == `f(a, b)`; pipe and `use` continuations deferred to v1+
- destructuring in let bindings and function parameters (tuples and structs)
- labeled break/continue with `@label` syntax (disambiguated from attributes by position)
- struct update syntax: `{ ..base, field: value }`
- enum methods (same syntax as struct methods)
- tuples as structural types: `(I32, Str)`, indexed with `.0`, `.1`
- array literals `[1, 2, 3]` create `List[T]`, fixed-size `[T; N]` for stack arrays
- numeric literals: plain int = `Int`, plain float = `F64`, suffixes `42I32`, `0.5F32`
- hex `0xFF`, binary `0b1010`, octal `0o77`, underscore separators `1_000_000`
- byte literals `'a'` as `Byte` type, no separate `Char` type
- strings: `String` (owned), `Str` (borrowed validated view), `[Byte]` (raw); literals are `Str`
- `f"..."` eager String, `t"..."` lazy Template (PEP 750); escape sequences `\n \t \\ \" \0 \u{XXXX}`
- multi-line strings with triple quotes `"""..."""`
- `#` line comment, `##` doc comment
- layout: implicit line continuation inside `() [] {}`; `;` optional same-line separator
- struct field defaults in definitions
- no wildcard imports — always explicit
- `try/catch` for Mojo interop only (not general error handling)

## Performance stance

Kero targets Rust/C-level performance. This is non-negotiable:

- No tracing GC, no reference-counting fallback
- Ownership + borrowing for all code
- Regions as the bulk-allocation primitive
- Zero-cost abstractions by default
- `unsafe` for explicit escape hatches

The borrow-checker tax on human developers is justified by agent-assisted development absorbing the ergonomic cost. Performance is never traded for developer convenience in the default case — convenience features (regions, `unsafe`) are opt-in rather than the baseline.

## Influence map

Kero pulls specific lessons from many languages and remains coherent on its own terms. No single language is copied wholesale.

### Tier 1

- **Rust:** ownership, borrowing, typed errors, `?`, tooling, lint culture, editions, `@derive`, expression-orientation, the `str`/`String` split
- **Zig:** explicitness, simple toolchain, cross-compilation, `defer`/`errdefer`, UFCS, comptime
- **Go:** workflow, formatting culture, standard tooling, modules, adoption UX, strong defaults
- **Elm:** compiler UX, clarity, constrained surface, invalid states hard to express
- **Kotlin:** structured concurrency, pragmatic static ergonomics, sealed variants, context parameters, `data class` derive
- **Swift:** concurrency, `async` position, protocol/value-oriented design, `borrowing`/`consuming`/`consume`, region-based isolation, readable compiled syntax
- **Scala 3:** `given`/`using` context parameters (basis for kero's `using` capability model)
- **Odin:** implicit `context` system for allocators/capabilities
- **Mojo/MLIR:** backend, hardware path, GPU/SIMD/parallel compilation, `[]` compile-time parameters

### Tier 2

- **Gleam:** coherent toolchain/product feel, `use` continuations
- **Elixir / F#:** `|>` pipe operator; F# units of measure (research/roadmap)
- **Elixir/Erlang:** supervision and concurrency culture
- **Crystal:** readable compiled surface with Ruby-like feel
- **OCaml:** ADTs, pattern matching discipline, pragmatic functional design
- **Nim:** memory-management pragmatism, UFCS, `##` doc comments
- **Ada/SPARK:** safety tooling, verification-oriented guidance
- **MoonBit:** snapshot testing, unified check, tooling UX, AI-native design decisions

### Tier 3

- **Haskell:** ADTs and type-driven design, selectively
- **Pony:** reference-capability ideas (evaluated, mostly rejected; see below)
- **Ruby/Python:** surface readability, expression tone, approachability; PEP 750 `t""`/`f""` template strings
- **Bend:** automatic parallelization via interaction combinators (research only)

### Evaluated and not adopted

- **Hylo:** `let`/`inout`/`sink` conventions — kero's `borrow`/`mut`/`owned` covers the same ground more readably.
- **Vale:** generational references — runtime safety technique incompatible with kero's no-runtime-check stance; its *regions* validate kero's bet.
- **Roc:** auto-cloning and `!`-effect coloring — silent cost and function coloring, both rejected.
- **Austral:** linear (not affine) types and capability-secure minimal core — linearity too restrictive; the "small core" stance adopted.
- **Carbon / Hare / C3:** `fn`/`var` minimal C-successor syntax — kero already has this; nothing distinctive.
- **Path B (refcounted default + regions):** 1.5-3x slower for typical code, still complex. See [research/ownership.md](../ai/research/ownership.md).
- **Effect handlers (Koka-style):** Runtime overhead (continuations, fiber stacks) incompatible with systems-language goals. Capability-passing covers 80% at 20% complexity. Deferred to v1+.
- **Automatic parallelization (Bend-style):** Compiler feature, not language feature. Tracked as research interest.
- **Substructural types beyond affine (linear/relevant):** Too restrictive for general programming.
- **Python interop:** Not a goal. Mojo handles Python compatibility; Kero targets Mojo as a backend.

### Rule for using influences

Do not copy any single language wholesale. Take specific lessons and keep the resulting language coherent on its own terms.

## Research references

The following PL research informs the design. Tracked as research directions:

- **Automatic borrow/lifetime inference** (OOPSLA 2026) — underpins kero's invisible-lifetimes principle
- **Prism typed perspectives** (PLDI 2026) — GPU kernel type representation
- **Reachability types** (PLDI 2026) — alternative to readers XOR writer aliasing
- **Toka Handle-Soul duality** — pointer identity vs value disambiguation
- **Spegion** — effect-based implicit, non-lexical, splittable regions (could relax strict non-escaping)
- **Revocable capabilities** (PLDI 2026) — decouple capability lifetimes from lexical scopes
- **Pure Borrow** (PLDI 2026) — Rust-style borrowing in pure functional settings
- **Automatic parallelization** — Bend-style compiler-driven parallelism for suitable code patterns

See `ai/research/` for full analysis.

## Design posture

### Human-first priorities

- readability, strong naming, visual chunking
- clear ownership intent and control flow
- actionable diagnostics, good refactoring support

### Agent-secondary priorities

- canonical formatting, low grammar ambiguity
- few equivalent spellings, explicit semantics at boundaries
- stable compiler diagnostics

### Benchmarking policy

Agent benchmarks should validate the design, not drive it. Useful metrics: parse success rates, first-pass compile rates, repairability after compiler errors, ownership/borrowing misuse rates, ambiguity detection. The language should not be distorted around token-cheap or benchmark-specific syntax.

## Strategic principles

1. Humans first, agents second.
2. Tooling is part of the language.
3. Small core, strong product.
4. No tracing GC, but easy memory management.
5. Ownership + regions is the central memory-management bet.
6. Compiler UX should be a flagship feature.
7. Do not copy Python semantics just because the syntax is readable.
8. Do not overfit to benchmark-driven agent syntax.
9. Do not overengineer v1.
10. Keep the backend strategy separate from the language identity.

## Explicit non-goals for early versions

- monad-heavy design
- pervasive currying
- lazy-by-default execution
- custom operators everywhere
- academic purity as the main user model
- full macro systems / user-defined attribute macros in v0
- giant package ecosystems in v0
- higher-kinded types in v0
- lifetime syntax (never — not just deferred)
- user-visible lifetimes / `'a` annotations
- a language identity built primarily around actors

## Summary

Kero is a new systems language targeting Rust/C-level performance with Python-like readability. Its foundational bets are strict ownership with no GC fallback, **invisible lifetimes**, **allocation as a tracked capability**, first-class regions for bulk memory management, typed recoverable errors, fully expression-oriented bodies, and structured concurrency. The borrow-checker tax that would normally make such strictness painful is reduced by strong diagnostics and agent-assisted development. The design combines Rust's safety and tooling rigor, Go's workflow simplicity, Elm's diagnostics, Kotlin/Swift/Scala's capability ergonomics, Zig's explicitness, and Mojo/MLIR's backend path.
