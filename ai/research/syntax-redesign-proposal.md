---
type: research
description: Syntax redesign proposal — rationale and before/after for the 2026-06-25 integration
status: superseded
---

# Syntax Redesign Proposal

Status: **superseded** by `design-revision-2026-07.md`. This doc records the
earlier rationale and remains historical context.

## Goal

Optimize kero's syntax for humans *and* agents without abandoning the foundational bets (ownership + regions + `[]`-generics + `{}`-for-data + capability-passing). Surveyed Rust, Zig, Swift 6, Kotlin, Scala 3, Odin, Gleam, F#, Elixir, plus Pony, Hylo, Vale, Roc, Austral, Carbon, Hare, C3, MoonBit, Mojo, Bend.

## Adopted changes

Each entry: change, source, rationale, tradeoff.

### 1. Full expression-orientation — ★★★
- **Source:** Rust block-expressions, Gleam, OCaml, Swift.
- **Change:** Function bodies evaluate to their last expression; `return` is early-exit only.
- **Rationale:** The old mandatory-`return` rule was justified by Rust's semicolon footgun (`x` vs `x;`), which does not exist in an indentation language with no statement-terminating semicolon. kero was *half* expression-oriented (`if`/`match` are expressions) — the worst of both worlds.
- **Tradeoff:** None material. Exit points remain statically discoverable.

### 2. `Never` / `!` bottom type — ★★★
- **Source:** Rust (`!`), TypeScript (`never`).
- **Change:** Diverging expressions (`return`, `break`, `abort`) have type `Never`, which coerces to any type.
- **Rationale:** *Required* by #1 so a `match` arm that early-returns can sit next to a value-producing arm.
- **Tradeoff:** One more built-in type to teach; well-understood.

### 3. Invisible lifetimes (hard principle) — ★★★
- **Source:** Inference research (Morphic/OOPSLA 2026), contrast with Rust.
- **Change:** No `'a` syntax, ever. The compiler infers or errors.
- **Rationale:** "Rust safety without Rust's lifetime syntax" is a primary differentiator, coherent with agent-absorbs-the-tax.
- **Tradeoff:** Some programs the compiler cannot prove will be rejected; diagnostics must be excellent. Tracked as research risk.

### 4. Allocation is a tracked capability — ★★★
- **Source:** Synthesis of Odin (context allocator) + kero's own capability model + Swift region isolation.
- **Change:** Ambient heap allocator always in scope; `region` shadows it; `@no_alloc` removes it → any allocation is a compile error.
- **Rationale:** Promotes the alloc-linter *hint* to a *type-system guarantee*. Unifies memory model with capability model. Predictable, explicit, zero-cost.
- **Tradeoff:** Top-level code without a `using` allocator uses the ambient heap — acceptable default.

### 5. Implicit context parameters (`using`) — ★★★
- **Source:** Odin `context`, Scala 3 `given`/`using`, Kotlin context parameters.
- **Change:** Capabilities declared in a trailing `using` clause; threaded down the call stack automatically; explicitly overridable.
- **Rationale:** Keeps capabilities visible in the signature (kero's goal) without per-call boilerplate. The 80/20 of effect handlers for capability passing.
- **Tradeoff:** Implicit threading can obscure what's in scope; the LSP must show active context. Acceptable.

### 6. `errdefer` — ★★★
- **Source:** Zig.
- **Change:** `errdefer` runs cleanup only on the error path (success skipped).
- **Rationale:** The missing piece for "own on success, clean up on failure" under strict ownership + `Result`. Without it, manual resource management is painful for sockets/locks/FFI handles.
- **Tradeoff:** Two defer flavors to distinguish; both well-motivated.

### 7. `@derive` — ★★★
- **Source:** Rust `#[derive]`, Kotlin `data class`.
- **Change:** Auto-derive `Eq`/`Ord`/`Hash`/`Debug`/`Clone`/`Default` for plain value types, via comptime reflection.
- **Rationale:** Removes the single largest source of value-type boilerplate. Zero runtime cost.
- **Tradeoff:** initial set is fixed; user-defined derive macros deferred.

### 8. UFCS + `|>` + `use` — ★★/★★/★
- **Source:** UFCS: Zig/Nim. Pipe: Elixir/F#/Gleam. `use`: Gleam.
- **Change:** `a.f(b)` == `f(a,b)`; `|>` pipe sugar; `use pat <- call` continuation sugar.
- **Rationale:** Eliminates method-vs-function distinction; fluent chains without baking helpers into types; linearizes nested callbacks.
- **Tradeoff:** Multiple ways to write the same chain; formatter/linter should canonicalize. Acceptable.

### 9. String split: `String` / `Str` / `[Byte]` — ★★
- **Source:** Rust `String`/`str`.
- **Change:** `String` (owned), `Str` (borrowed validated UTF-8 view), `[Byte]` (raw). Literals are `Str`.
- **Rationale:** Separating validated text from raw bytes is a correctness win; the old "`borrow [Byte]` for strings" lost UTF-8 validity at the type level.
- **Tradeoff:** Three concepts instead of two; justified.

### 10. `T?` + `if let` + `?` on Optional — ★★
- **Source:** Swift `T?`, Rust `if let` / `?` on Option.
- **Change:** `T?` sugar for `Optional[T]`; `if let` refutable binding; `?` propagates both `Result` and `Optional`.
- **Rationale:** Consistency with the `?.`/`??` operators already chosen; `if let` covers the "unwrap or continue" case `?` doesn't.
- **Tradeoff:** `?` now has two meanings by context (Result vs Optional) — resolved by the enclosing function's return type.

### 11. `extend Type: Protocol` — ★★
- **Source:** Swift.
- **Change:** Conformance via `extend Type: Protocol`; plain `extend Type:` adds methods.
- **Rationale:** `extend ... as` read oddly (extend implies add members; as implies rename). Swift's form unifies both readings.
- **Tradeoff:** Minor stylistic.

### 12. Async position — ★★
- **Source:** Swift.
- **Change:** `fn foo() async -> T` (async after params, before arrow).
- **Rationale:** Async is a property of the call type, not a prefix. Scales with other markers. Settles open task `mirz`.
- **Tradeoff:** Breaks the `async fn` familiarity; deliberate.

### 13. Closure `{}` collision fix — ★★
- **Source:** Internal coherence (kero's `{}`-for-data rule).
- **Change:** Closures never use braces; capture lists use `[...]` immediately after `fn`; multi-line closures use indented blocks.
- **Rationale:** The old design reserved `{}` for data yet used `{mut count}` capture lists — a direct violation. Capture lists and struct literals were visually identical.
- **Tradeoff:** `[...]` for captures slightly echoes generics syntax, but position (after `fn`, before params) disambiguates.

### 14. Unit type `()`, `Void` alias — ★★
- **Source:** Rust `()`, internal fix.
- **Change:** `()` is the unit type and value; `Void` is a readable alias; `Ok(())`.
- **Rationale:** The spec said `struct Void` while examples used `Ok(())`. Inconsistency. `()` as unit aligns with tuple syntax.
- **Tradeoff:** `-> Void` reads better than `-> ()` in signatures; both allowed.

### 15. Gap-fills
- **Integer overflow:** trap in debug, wrap in release; explicit `.wrapping_*`/`.checked_*`/`.saturating_*`. Required for a systems language; spec was silent.
- **Trap vs propagation:** traps abort (no cleanup guarantee); `?`/`return Err` are normal returns (cleanup runs). Makes `errdefer` sound.
- **`##` doc comments:** Nim/Raku precedent; `#` is line comment, `##` is doc.
- **Layout rule:** implicit continuation inside `() [] {}`; `;` optional same-line separator. Specified so multi-line expressions work without `\`.

## Surveyed and rejected

| Language | Offered | Verdict |
|---|---|---|
| Pony | Reference capabilities (`iso`/`val`/`tag`/...) | Too complex; rejected readers-XOR-writer in favor of simpler borrowing + reachability research. |
| Hylo | `let`/`inout`/`sink`/`set`, `&`-mutation | Same coverage as kero's `borrow`/`mut`/`owned`; `inout`/`&` not better than `mut`. |
| Vale | Generational references (runtime) | Runtime technique; incompatible with no-runtime-check stance. Regions validate kero's bet. |
| Roc | Auto-cloning, `!`-effect coloring | Silent cost + function coloring; both rejected. |
| Austral | Linear (not affine) types | Too restrictive for general programming; "small core" stance adopted. |
| Carbon/Hare/C3 | `fn`/`var` minimal C-successor syntax | kero already has this; nothing distinctive. |
| Julia | Multiple dispatch, units | Multiple dispatch is a big shift away from method/protocol model; units kept as ★ roadmap (F#). |

## Future roadmap

- Region isolation / `sending` (Swift 6) beyond strict non-escaping.
- `break` with value (expression-oriented loops).
- Default type parameters; variadic generics.
- Higher-kinded types.
- Effect handlers (library feature, backward-compatible with `await` + `using`).
- User-defined attribute macros / comptime metaprogramming.

## What stays unchanged (the foundation is right)

`[]`-generics, `{}`-for-data, borrow-by-default, `Result`/`?`, regions, `defer`, `nobreak`, `is` narrowing, `comptime`, `test`, `extern "C"`, capability-passing-over-effects. These differentiators are strong and were not traded.
