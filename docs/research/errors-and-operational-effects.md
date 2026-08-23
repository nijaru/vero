# Typed failure and operational effects

Status: **active vNext design direction**. This document refines the error/effect
parts of `vnext-design-baseline.md` and the old normative
`errors-and-effects.md`.

Kero needs enough effect information to make systems/runtime guarantees
composable, but should not turn every function type into a research-grade effect
row or make resumable continuations part of ordinary control flow.

## Decision summary

Kero should use:

1. `Result[T, E]` for recoverable failure and `Optional[T]` for absence;
2. fixed built-in `?` propagation for those forms, not a user-programmable
   arbitrary control-flow protocol;
3. explicit/coherent error conversion at propagation boundaries;
4. concrete, open/non-exhaustive, opaque, or dynamically erased error surfaces
   chosen deliberately by API authors — no inferred structural error union in
   public signatures;
5. traps for violated safety/program invariants; traps do not unwind and do not
   promise cleanup;
6. a finite set of **operational effect facts** tracked by the compiler;
7. source-visible negative guarantees such as `@no_alloc`, `@no_trap`, and
   concurrency-profile `@no_block` when callers rely on them;
8. symbolic effect propagation through higher-order/generic callables;
9. authority/IO capabilities as ordinary typed values rather than type-level
   effect names or ambient provider search;
10. optional debug error-propagation traces rather than exception-stack
    semantics;
11. no general algebraic effect handlers/resumable exceptions in ordinary Kero
    until an overwhelming workload demonstrates that structured functions,
    results, projections, async, generators, and explicit domains are
    insufficient.

## 1. Recoverable failure remains a value

Canonical form:

```text
Result[T, E]
Optional[T]
```

Compact `T!E` result syntax should be removed from the target language. `T?` can
remain as the one compact optional spelling if the syntax pass confirms it is
clear.

A function returning `Result[T, E]` returns `Ok(value)` or `Err(error)` as an
ordinary value. This gives one ownership/drop model for success and failure and
makes errors easy to store, map, inspect, send, or aggregate.

Kero has no portable stack-unwinding exception path.

## 2. `?` is intentionally not fully user-programmable

`?` performs one well-defined language transformation for `Result` and
`Optional`:

- unwrap success/presence;
- on error/absence, perform an early **normal** return;
- run ordinary deterministic normal cleanup;
- consume/move affine payloads under ordinary ownership rules.

Rust's 2026 project aims to stabilize the general `Try` trait so arbitrary types
can customize `?`. That is useful for Rust's mature ecosystem and experiments
such as traced results, but it also turns a visually tiny operator into an
extensible control-flow protocol.

Reference:
- <https://github.com/rust-lang/rfcs/blob/master/text/3935-Project-Goals-2026.md>

Greenfield Kero should initially keep `?` closed. Tracing, validation
accumulation, parser control, async, and generators can use explicit named
abstractions until a recurring pattern proves a generalized operator is worth
the additional semantic/agent/tooling complexity.

## 3. Error types are API design, not inferred transitive unions

Zig's inferred error sets are concise but make an inferred-error function
implicitly generic, complicate function pointers/target consistency, and are
incompatible with recursion in the current language documentation.

Reference:
- <https://ziglang.org/documentation/master/#Inferred-Error-Sets>

Swift's typed-throws design likewise explicitly warns that precise public error
types constrain implementation/library evolution and deliberately avoids
computing arbitrary structural unions of multiple thrown types.

Reference:
- <https://github.com/swiftlang/swift-evolution/blob/main/proposals/0413-typed-throws.md>

Kero should therefore require an explicit public error **surface**, while still
letting local implementation errors be inferred/checker-assisted.

Useful public choices:

### Closed concrete enum

```text
enum ParseError:
    InvalidToken(...)
    UnexpectedEof
```

Best when callers genuinely benefit from exhaustive handling.

### Open/non-exhaustive error enum

For a library that wants named stable cases while retaining ability to add
cases. Callers must include an unknown/fallback path.

### Opaque owned error

For APIs that want stable source shape without exposing implementation taxonomy.
The package owns a concrete internal error representation behind a public opaque
wrapper/protocol surface.

### Explicit erased dynamic error

At application/plugin boundaries where heterogeneous errors are intentionally
collected/rendered.

Kero never silently widens a closed error into a global `anyerror`-style set.

## 4. Error conversion

`?` may convert `E1 -> E2` only through one coherent explicit conformance such as
`From[E1] for E2` owned by the source/target protocol coherence rules.

This conversion is **specific to propagation**. It does not become a general
implicit value-conversion system or participate in overload resolution.

The source error is consumed when affine. A conversion cannot secretly retain a
borrow to a temporary error unless the result's dependency contract explicitly
permits it.

## 5. Result errors are must-use

`Result` and `Optional` remain must-use values.

Ignoring them requires an explicit discard binding/operation, and spawned-task
failure uses the stronger must-observe rule from the async design.

Swift only recently introduced diagnostics for discarded throwing task handles
after years of `Task {}` being able to swallow errors; Kero should make
error/result obligations explicit from the beginning.

Reference:
- <https://github.com/swiftlang/swift-evolution/blob/main/proposals/0520-discardableresult-task-initializers.md>

## 6. Traps are not errors

A trap represents a violated programmer/runtime safety condition or explicit
terminal assertion, for example:

- safe bounds failure;
- checked integer overflow;
- invalid checked cast;
- failed `assert`;
- explicit `abort`/unreachable contract violation;
- allocator failure from an infallible allocating constructor.

A trap terminates according to the target/runtime policy and does **not** unwind
Kero frames or guarantee cleanup.

This keeps trap handling compatible with kernels, firmware, aborting hosted
runtimes, and optimization. Code that needs recovery uses a fallible API before
the trap boundary.

## 7. The effect set is operational and finite

The compiler tracks independent facts rather than one generic “impure” bit.
Initial dimensions should include at least:

```text
allocation:   none | may
trap:         none | may
blocking:     none | may        # meaningful in concurrency/runtime profiles
suspension:   no | yes          # async signature/control-flow property
foreign:      no | yes/details
unsafe_body:  no | yes          # locally audited unsafe implementation facts
```

Additional hardware/profile facts can exist (for example volatile/MMIO) when a
caller/compiler actually needs them.

Do **not** encode filesystem/network/database authority as an abstract effect
row. Those are ordinary explicit typed handles/capabilities.

The distinction matters:

- `may allocate` is a cost/resource fact;
- `may trap` is a control-safety guarantee;
- `may block` is scheduler/latency relevant;
- `async` changes suspension/frame semantics;
- `contains unsafe` is an audit fact, not a caller obligation if the wrapper
  restores invariants;
- filesystem authority is a value the caller can possess or withhold.

## 8. Negative guarantees are public contracts

Most functions do not need source annotations for what they *may* do; the
compiler infers summaries.

When callers depend on an absence of an operation, source/API can require it:

```text
@no_alloc
@no_trap
@no_block
fn realtime_process(...):
    ...
```

`@no_block` is relevant only in profiles that distinguish scheduler suspension
from host-thread blocking.

These are verified transitive contracts, not optimization hints.

A provider/foreign call satisfies a negative guarantee only when its adapter has
a checked/versioned contract. Unknown code is conservatively `may`.

## 9. Higher-order code needs symbolic effect composition

A plain closed summary is insufficient for generic callbacks.

Consider:

```text
fn for_each[T, F](items: Span[T], f: F)
```

The body of `for_each` may itself allocate nothing and never trap, but its
**caller's** effective behavior depends on `f`.

Kero should represent public effect metadata symbolically:

```text
Effects(for_each(f)) = LocalEffects(for_each) ∪ Effects(f.call)
```

The source syntax need not expose mathematical rows. A callback constraint can
state only required negative guarantees when needed:

```text
# conceptual syntax only
where F: Callable[T, ()], F: no_alloc, F: no_trap
```

or a dedicated effect constraint syntax chosen later.

This is a small finite Boolean/product algebra, not open-ended algebraic effect
polymorphism.

It solves important real cases:

- `@no_alloc` numeric loops taking callbacks;
- interrupt/critical-section code requiring no trap/block/suspend;
- allocator hooks;
- destructors/cleanup callbacks;
- embedded kernels;
- generic adapters that should preserve a callback's failure/operational
  guarantees.

The compiler can infer the symbolic formula from a checked generic body and
require public source to acknowledge any externally relevant guarantee.

## 10. Effect constraints are separate from protocol behavior

Do not encode `NoAllocCallable`, `NoTrapCallable`, `BlockingCallable`, etc. as a
combinatorial family of nominal protocols.

Callable behavior and operational effects are orthogonal:

```text
CallableOnce[Input, Output]
CallableMut[Input, Output]
Callable[Input, Output]
```

plus independent effect constraints/metadata.

This avoids a protocol explosion and lets the compiler reason compositionally.

## 11. No general effect handlers in ordinary Kero

Koka and Effekt show that typed effect handlers can be elegant and highly
expressive. Koka can define exceptions, async, generators, and other control
abstractions as handled effects.

Reference:
- <https://github.com/koka-lang/koka>

But that expressiveness comes from capturing/manipulating continuations — a
fundamentally different control and resource model.

OCaml 5 exposes one-shot effect handlers and explicitly documents why
continuation linearity matters for sockets/file descriptors. Its compiler does
not statically ensure effects are handled; failing to resume a captured
continuation can leak the fiber and any resources it owns.

Reference:
- <https://ocaml.org/manual/5.3/effects.html>

Recent Yarrow research (2026) exists specifically because combining algebraic
effect continuations with region-based memory is difficult: non-local control
breaks ordinary region stack discipline and multi-shot handlers break the
single-exit invariant.

Research:
- Yarrow: Reconciling Effects Handlers and Region-Based Memory Management
  (arXiv:2607.15876)

This interacts directly with Kero's differentiators:

- affine resources;
- dependent views;
- deterministic destruction;
- regions/domains;
- direct-style async;
- kernel control flow;
- simple executable/formal semantics.

Therefore general user-defined resumable effects are **not** part of the
baseline.

The compiler may internally use continuation/state-machine transformations to
implement async/generators, but source semantics remain dedicated and auditable.

Revisit only after representative application/framework workloads demonstrate a
problem that cannot be solved cleanly by libraries/structured control and is
worth expanding the abstract machine.

## 12. Generators/iterators should not require general handlers

Borrowing iteration should use the dependent-view/projection model and explicit
iterator/cursor protocol.

A generator convenience syntax may later lower to a compiler-owned one-shot
state machine whose ownership, suspension, and frame semantics are specified.
It need not expose arbitrary delimited continuations or effect handlers.

This keeps resource ownership inspectable and lets `yield` have one language
meaning if it is eventually added.

## 13. Debug error-return traces

Zig's error return traces are a useful systems debugging feature: they record the
propagation sites an error passed through without requiring exception unwinding.

Kero should support optional **error propagation tracing** in debug/instrumented
profiles.

When enabled, the runtime/tooling can attach/source-map a propagation chain for
`?` sites:

```text
read_config -> parse_document -> load_project
```

The semantic `Result[T, E]` representation does not need to change in normal
optimized builds. Instrumentation may use side metadata/thread/task-local debug
state or a traced wrapper/provider.

The feature must be profile-visible because it has runtime/code-size cost; it
cannot silently make `Result` allocation-heavy.

## 14. Cleanup effect rules

`Drop` stays synchronous and non-fallible.

A `defer` action:

- returns `()`;
- cannot use `?` to replace the enclosing result;
- may be synchronous or, in async functions, contain explicit `await` under the
  async-cleanup rules;
- remains subject to `@no_alloc`, `@no_trap`, and other enclosing guarantees.

If cleanup failure matters, it is explicit ordinary control flow before return.

This avoids C++/exception-style destructor-failure arbitration and keeps one
visible failure path.

## 15. `@no_trap` meaning

`@no_trap` means the compiler can prove no execution reachable under the
function's declared preconditions reaches a Kero trap operation.

It rejects or requires proof for:

- unchecked bounds-risking safe indexing;
- trapping integer arithmetic where overflow is not proven impossible;
- infallible allocation;
- assertions that are not statically discharged;
- trapping casts;
- transitive calls that may trap;
- callbacks whose symbolic effect may trap.

It does **not** mean “machine cannot fault from hardware failure” or “foreign
undefined behavior is recoverable.” Unsafe/foreign assumptions remain separate
proof obligations.

This is particularly useful for:

- kernels/interrupt contexts;
- realtime audio/DSP;
- device kernels;
- lock-free algorithms;
- cryptographic routines;
- hard control loops.

## 16. Preconditions versus traps

A future verification contract may state:

```text
requires index < items.len
```

If the compiler/verifier proves callers satisfy that precondition, the body can
satisfy `@no_trap` even when an internal indexing operation would otherwise need
a trap check.

Do not reinterpret unchecked user assertions as optimizer assumptions.
Only explicit verified preconditions/unsafe assumptions can justify removing a
safety path.

## 17. Effect metadata and API evolution

Public negative guarantees are API promises.

Changing:

```text
@no_alloc fn f
```

to a may-allocate implementation is source/API breaking for callers that rely on
the guarantee.

Making a function *more* constrained (`may alloc` -> verified no alloc) is
compatible.

The API diff tool should similarly track no-trap/no-block/suspension and
symbolic callback-effect relationships.

## 18. Acceptance suite

Before stabilizing errors/effects, require:

1. closed concrete error enum and exhaustive handling;
2. open/evolvable library error surface;
3. opaque no-allocation embedded error surface;
4. coherent `From` conversion through `?`;
5. recursive function with explicit error type (contrast Zig inferred errors);
6. function pointer/callback carrying precise result type;
7. `@no_alloc` higher-order loop requiring no-allocation callback;
8. `@no_trap` numeric/indexing proof;
9. symbolic effects through two levels of generic callbacks;
10. foreign adapter under no-alloc/no-trap contracts;
11. async callback where suspension and blocking remain separate;
12. debug error propagation trace with zero representation cost when disabled;
13. rejected generalized-control-flow `?` experiment showing why fixed semantics
    are easier to inspect;
14. resource/region example showing why general multi-shot effects would expand
    the ownership abstract machine;
15. compare equivalent Rust, Zig, Swift typed-throws, Go error, and Koka/Effekt
    examples on source clarity, API evolution, runtime representation, and
    compiler complexity.

## Current recommendation

Kero should distinguish two questions that languages often conflate:

> **What recoverable value can this operation return?** — `Result[T, E]`.
>
> **What operational guarantees does executing it require/provide?** — finite
> compiler effect facts and negative contracts.

That is enough expressive power for systems, realtime, async, and generic code
without committing Kero's ordinary control flow to a general continuation/effect
calculus.