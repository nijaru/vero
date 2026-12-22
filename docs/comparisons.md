# Cross-language design comparisons

How Vero's core semantics compare with peer languages, and what concrete
caller edits drove each decision. The [specification](spec/README.md) and
[standard library](stdlib.md) own current rules.

## Find a decision

| Axis | Key peers | Vero's choice |
| --- | --- | --- |
| [Ownership & views](#ownership-and-views) | Rust, Hylo, Mojo, Swift, Goose | Mutable value semantics (`read`/`mut`/`take`) + `from` view dependencies + `Mut[T]`/`MutSpan[T]`, no `'a` lifetime parameters. |
| [Errors & invariants](#errors-and-invariants) | Rust, Zig, Swift, Go, Odin, Gleam | Typed `T ! E` (`Result[T, E]`), `?`, `catch`, `??`, and compiler-builtin `.or_trap()` for call-site invariant aborts. |
| [Numerics & SIMD](#numerics-and-simd) | Zig, Rust, Swift, Go, C++ | Checked integer arithmetic by default; 3 shape-preserving conversions (`widen`, `exact`, `round_to`) uniform across `Simd[T, 1] == T`. |
| [Streaming adapters](#streaming-adapters) | Rust, Zig, Go, Swift | Borrowed `view struct` adapters via `Mut[S]` (`json.Writer.new(mut sink)`), avoiding sink ownership loss on `?`. |
| [Effects & purity](#effects-and-purity) | Blood, Koka, Effekt, Roc | Binary `pure` + scoped `via` callbacks instead of algebraic effect rows. |
| [Generics & tooling](#generics-and-tooling) | Rust, Zig, Go | Check-once generics with one authoritative checked program; no post-specialization rechecking. |

## Select reference models

Pick models that challenge Vero's defaults from opposite sides:

- **Ownership & aliasing:** Rust (explicit lifetimes `&'a mut T`), Hylo
  (mutable value semantics and subscripts), Swift 6.2 (`~Escapable`, `Span`),
  Mojo (origins).
- **Failure & resource cleanup:** Zig (error unions, `defer`, `catch`), Swift
  (typed throws, `try!`), Rust (`Result`/`Option`, `.unwrap()` + `#[track_caller]`),
  Odin (`or_return`/`or_else`), Go (explicit errors, `defer`).
- **Numerics & data-parallel compute:** Zig (unified scalar/`@Vector` casts),
  Rust (`From`/`TryFrom`), Swift (policy-named initializers), CUDA/Metal/SPIR-V
  compute models.
- **API compactness & effects:** Go (`strings.Cut`), Python (named default
  arguments), Blood (`needs`/`fails`, refinements), Koka/Effekt (effect rows).

## Ownership and views

- **Vs. Rust:** Rust's `&'a T` / `&'a mut T` is maximally expressive, including
  storing references in arbitrary structs, at the cost of lifetime parameter
  syntax and borrow-checker complexity (e.g. lending-cursor filter extraction
  needing Polonius). Vero keeps `read`/`mut`/`take` parameter intents, lexical
  `from` return dependencies, yielding `accessor`s (`with`), and non-`Storable`
  views (`Str`, `Span[T]`, `MutSpan[T]`, `Mut[T]`). Callers get zero-copy
  views and LLVM `noalias` without writing `'a`.
- **Vs. Swift / Hylo:** Vero adopts Hylo's mutable value semantics and Swift's
  non-escaping `Span` model, adding `Mut[T]` (the 1-element counterpart to
  `MutSpan[T]`) so adapters like `json.Writer[S]` can borrow a single writable
  sink in pure safe Vero without taking ownership.
- **Vs. Goose:** Data-stack ownership broke generic `swap` on two resizable
  buffers; Vero keeps constant-cost ownership transfer (`take`) on `Text`/`List`.

## Errors and invariants

- **Vs. Go / C:** Silent error ignoring is prevented (`Result` is `@must_use`).
- **Vs. Rust:** Rust's `.unwrap()` eliminates trapping API twins via hidden
  `#[track_caller]`, but its name hides that it aborts. Vero's `.or_trap()` is
  a compiler-lowered builtin on `Result` and `Option` that reports the exact
  caller `file:line:col`, explicitly names `trap`, and preserves affine moves
  and dependent view loans.
- **Vs. Swift:** Swift's postfix `!` is shorter, but in Vero `!` already
  denotes fallible error headers (`-> T ! E`) and 1-character punctuation
  visually collides with recoverable `?` while actually aborting without
  running `defer` cleanup.
- **Vs. Zig:** Zig's `catch unreachable` is compositional (no `try_*` twins),
  but `unreachable` is UB in ReleaseFast. Vero traps are always safe defined
  aborts in every build mode, and `.or_trap()` chains without outer parentheses.
- **Owner recovery on refusal:** Ordinary `push`/`insert`/`new` drop rejected
  inputs and return `AllocationError` so `?` composes cleanly with `@from`;
  `*_recover` variants return `(Error, T)` only when the caller needs the
  rejected owner back for retry.

## Numerics and SIMD

- **Vs. C / Go:** Implicit or `T(x)` casts silently truncate, flip signs, or
  round—hiding bugs across module edits.
- **Vs. Rust:** Rust splits `as` (lossy), `From` (lossless, broken for
  `u32 -> usize`), `TryFrom` (no float support), and `Simd::cast` (separate
  lossy vector API).
- **Vs. Zig:** Zig unifies scalars and `@Vector` casts with clean hardware
  lowering, but `@intCast` mixes lossless widening with trapping checks and
  `@floatFromInt` silently rounds `i64 -> f64`.
- **Vs. Swift:** Swift names policies (`Int(exactly:)`), but bare `Int(x)`
  mixes lossless widening, trapping narrowing, and rounding.
- **Vero's synthesis:** Three shape-preserving methods uniform across scalars
  (`Simd[T, 1] == T`) and `Simd[T, N]`:
  1. `x.widen[D]()` — statically proven lossless across both 32- and 64-bit
     native `int`/`uint` targets (including `i8/u8/i16/u16 -> f32/f64`,
     `i32/u32 -> f64`, `f32 -> f64`, `int -> i64`, `uint -> u64`, `Index[N] -> int`).
     Producer edits (`u8 -> u32`, `i32 -> i64`) fail at compile time.
  2. `x.exact[D]()` — always fallible whole-vector `Result[Simd[D, N], NumericError]`.
     Composes with `trunc()`/`floor()`/`ceil()`/`round()` (fused in MLIR to
     skip redundant fractional checks) and `.or_trap()` for invariants.
  3. `x.round_to[D]()` — total IEEE 754 round-to-nearest-ties-to-even.

## Streaming adapters

- **Why `Mut[T]` beats owning wrappers:** An owning `json.Writer[S]` forced
  every caller (`logscope`, `vquery`, `shelf`) to move its sink in, thread it
  by value through recursive traversals, immediately recover it via `finish()`
  or `into_inner()`, and lose it on `?`.
- **Why `Mut[T]` beats closure-only `json.write`:** Real callers like JSONL
  re-serialization interleave domain errors (`AllocationError` from string
  decoding) with `json.WriteError[IoError]` via `?`, which fights a single-error
  callback signature.
- With `Mut[S]` (`{ ptr: *mut S }`, affine, non-`Storable`, LLVM `noalias`),
  `json.Writer.new(mut out)` borrows `out` cleanly, keeps `out` alive after `?`,
  eliminates `into_inner()`, and generalizes to every future streaming adapter
  in pure Vero.

## Effects and purity

- **Vs. Blood (`needs`/`fails`) & Koka/Effekt:** Vero keeps binary `pure` and
  scoped `via` callbacks instead of algebraic effect rows. Pure cores stay
  isolated and I/O boundaries parameterize cleanly (`Pull`, `Write`, `TextSink`)
  without effect-polymorphism overhead. Reopen only if multi-layer services
  show material capability-plumbing friction.

## Generics and tooling

- **Vs. Zig:** Zig's `comptime` checks generic bodies per instantiation,
  delaying errors until a caller instantiates them. Vero checks generic bodies
  once against declared bounds, matching Rust's modular checking while lowering
  through a single checked program shared by MLIR, SPIR-V, Metal/CUDA, LSP,
  and `vero inspect --api`.

## Compare by workload

Representative cross-module workloads maintained in the repository:

- **Fixed-page & wire codecs** ([fixed-page](specimens/fixed-page/README.md),
  [Inventory](../tests/fixtures/inventory/README.md)): zero-copy views,
  generic fallible `read_le[T]`/`read_be[T]`, `widen`/`exact`/`.or_trap()`,
  and refusal retry without partial state.
- **Log aggregation & streaming JSON** ([Logscope](../examples/logscope/README.md),
  [Ledger](../examples/ledger/README.md)): `Pull`/`Each` iteration, `@from`
  error boundaries, borrowing `json.Writer[S]`, and bounded I/O.
- **Concurrent services & C FFI** ([KV server](specimens/kv-server/README.md)):
  structured `scope` cancellation, bounded channels, and `unsafe`/`extern "C"`
  isolation.
- **Portable CPU/GPU compute** ([Physics table](specimens/physics-table/README.md),
  [GPU transpose](specimens/gpu-transpose/README.md)): columnar `Table`,
  `Simd[T, N]`/`Mask[N]`, `Index[N]`, and device quiescence.
