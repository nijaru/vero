# Implementation priorities

Status: implementation handoff after the August 2026 design review. This document distinguishes work that is ready to implement from research that must remain evidence-gated.

## Current conclusion

Kero has enough semantic direction to move from broad language-design review back to compiler implementation.

Do not widen the language surface now. The highest-value work is to make the already-selected `general-program-v0` contract executable end to end through one canonical KIR artifact, while keeping a few later-profile research lanes explicit and separate.

The governing principle is:

> Hide proof complexity when the compiler can prove it; expose semantic cost or a source contract only when the relationship is genuinely ambiguous.

## P0 — finish the general-v0 semantic path

This is the main implementation critical path.

### 1. Enforce the profile before later semantics leak in

General-v0 source must reject deferred/prototype productions before name/type/ownership checking gives them accidental semantics.

Keep positive, negative, migration, and diagnostic fixtures for each migrated form.

### 2. Lower executable source through canonical KIR

Every supported general-v0 executable family should lower to the same validated `kero.kir.v0` contract.

Do not add source-shape execution shortcuts when the KIR builder lacks an operation. Widen KIR deliberately instead.

### 3. Emit one canonical artifact

`check` should produce one canonical validated artifact containing at least:

- source digest;
- selected profile/target digest;
- typed KIR;
- stable source origins;
- semantic facts required by downstream validation.

### 4. Make every execution path consume that artifact

`run`, `test`, the interpreter, and native/backend adapters should consume the exact validated artifact rather than reparsing source or maintaining parallel execution semantics.

Delete legacy/source-scanning paths as their KIR replacements become complete.

### 5. Require parity

For every supported workload family compare, as applicable:

- interpreter result;
- native result;
- diagnostics;
- exit status;
- source origins;
- canonical KIR digest;
- cleanup/ownership events where instrumented.

A path that bypasses KIR is a gate failure, not a harmless alternate implementation.

### 6. Continue Kero dogfood

Move bounded compiler/tooling components into Kero as the language can express them. Choose components that exercise real language semantics and deterministic tooling rather than showcase applications.

## P0 correctness invariants

Do not trade these away to accelerate coverage:

- affine use-after-move prevention;
- deterministic destruction on normal exits;
- typed errors instead of exceptions in portable Kero;
- explicit owning allocation;
- all safe indexing checked unless a proof removes the check;
- integer overflow traps independent of build mode;
- no hidden clone, RC, vtable, allocator, or provider behavior;
- stable source-order evaluation where specified;
- backend adapters preserve Kero semantics rather than define them.

## P1 — compiler/tooling quality that supports both humans and agents

These can proceed alongside P0 when they use the same semantic facts rather than introducing a parallel architecture.

1. canonical formatter fixed point;
2. stable machine-readable diagnostic codes/spans/related locations;
3. structured fix-its with applicability classes;
4. deterministic diagnostic ordering;
5. source-to-KIR origin queries;
6. basic semantic queries for type, symbol, ownership mode, move/drop state, and effect summary;
7. compile/typecheck normative documentation examples automatically;
8. keep deferred/prototype examples in a separately labeled validation lane.

See `agent-ergonomics.md`.

## P2 — dependent values and user-defined zero-copy abstractions

This is the most important post-v0 semantic research lane, but it is not a reason to destabilize v0 now.

The current direction in `dependent-values.md` is accepted as the working model:

- local provenance/lifetime reasoning remains compiler-inferred;
- dependent non-owning values carry internal dependency sets;
- aggregates propagate those dependencies structurally;
- user-defined safe views should be buildable from foundational zero-cost view types such as `Ref`, `MutRef`, `Span`, and an exclusive span form;
- public source annotations appear only for genuinely ambiguous multi-source result relationships;
- metadata erases before ordinary machine lowering.

Implementation work now may prepare internal data structures for this direction, but must not commit surface syntax such as the candidate `from a, b` spelling.

## P2a — associated types and borrowing iteration

Associated types should move up the post-v0 priority list because generic zero-copy iteration needs a way to express iterator/item relationships without boxing or copying.

Do not freeze a conventional `Iterator[T]` model as Kero's final abstraction if it prevents:

- borrowing move-only elements;
- iterator-owned scratch spans;
- disjoint mutable chunks;
- zero-copy parser/database/network cursors.

Evaluate chunk/span-oriented iteration as part of the dependent-values work.

Do not implement higher-kinded types merely to solve this problem unless evidence shows associated types/projections are insufficient.

## P2b — raw pointer provenance

Before public FFI or kernel-level pointer APIs stabilize, define and test the abstract pointer model in `raw-pointer-provenance.md`.

Key requirement: integer address and access provenance are not equivalent.

Prepare KIR and unsafe-operation classification so future implementation can distinguish provenance-preserving pointer operations from explicit address exposure/reconstruction.

Do not invent final API names during unrelated pointer lowering work.

## P2c — concurrency semantics before implementation

The deferred concurrency proposal now has accepted semantic corrections that must be treated as part of the target design rather than optional research:

1. dynamic nurseries are resultful `TaskGroup[T, E]`, not resultless-only `TaskGroup[E]`;
2. resultful groups collect owned results explicitly instead of providing a generic result-discarding join;
3. host-thread blocking and task suspension are independent properties, and correctly offloaded blocking work does not make the awaiting async caller `blocking`;
4. structured tasks do not silently extend iteration-local borrow lifetimes.

The current proposal in `docs/spec/concurrency.md` therefore uses:

- `TaskGroup[T, E]` with `T = ()` for resultless children;
- `collect()` for deterministic creation-order result transfer;
- `join()` only on `TaskGroup[(), E]`;
- group-owned child results with explicit dependency/provenance preservation;
- a precise group-error arbitration rule without claiming cancellation-sensitive failures are globally deterministic;
- non-blocking ordinary task-group children;
- an explicit checked blocking-offload boundary with bounded admission and structured ownership/cancellation;
- ordinary lexical capture bounds inside structured concurrency.

Before implementation, validate those rules with focused fixtures for:

1. dynamic fan-out returning affine child results;
2. creation-order collection under intentionally randomized completion timing;
3. rejection of a result-discarding `join()` on `TaskGroup[T, E]` when `T != ()`;
4. child failure after some successful results have completed;
5. deterministic dropping of retained successful results on failure;
6. two cancellation schedules that expose different subsets of domain failures, proving the spec does not overclaim deterministic error identity;
7. deterministic error aggregation by returning per-child domain `Result` values as `T` and collecting in creation order;
8. cancellation while a child owns affine resources;
9. rejection of a task that borrow-captures an iteration-local binding beyond that iteration;
10. acceptance of a stable outer borrow plus copied iteration index/key;
11. transfer of a dependency-free affine child result and, once dependent values exist, a checked dependent result whose anchors remain live and `Sync`;
12. bounded channel backpressure and ownership return at cancellation commit points;
13. rejection of a blocking child passed directly to an ordinary task group;
14. explicit offload of a synchronous blocking provider call without propagating `blocking` to the async caller;
15. non-cooperative blocking work during cancellation/shutdown;
16. long-lived blocking service work that must not occupy the bounded offload pool indefinitely.

Do not implement completion-order task-group iteration, detached tasks, actors,
`select`, MPMC channels, or long-lived service-thread syntax merely to satisfy
these fixtures. Those remain separate workload-gated features.

## P3 — systems/freestanding validation

Run this as a parallel validation track, not as a general-v0 expansion project.

See:

- `systems-freestanding.md`;
- `kernel-readiness.md`.

The eventual track must prove no mandatory hosted OS/libc/Mojo runtime/global allocator, explicit linker/entry/output control, ABI/FFI, volatile/MMIO, atomics, initialization-state handling, assembly/intrinsics, debugger usability, and architecture-correct x86-64/AArch64 output.

Do not begin a second complete kernel. Build K0-K7 probes first.

## P3a — verified critical-context guarantees

`@no_alloc` is already a useful model for transitive negative guarantees.

Research a similar semantic guarantee for no-trap code because allocators, interrupt-disabled code, schedulers, real-time code, and certain kernels may require it.

Do not commit spelling yet. First answer:

- which operations count as potential traps;
- how foreign/provider calls state assumptions;
- whether bounds/overflow checks make a function trapping unless proved eliminated;
- how generic call summaries compose;
- what diagnostics show the shortest violating path;
- whether the contract remains usable without a broad effect calculus.

`no_block` and `no_suspend` belong to later concurrency/provider work and should follow the same evidence standard. They must remain distinct guarantees: a callable may suspend without blocking a worker, and a synchronous callable may block without suspending.

## Explicitly not on the current implementation critical path

Do not prioritize these ahead of the general-v0 artifact path:

- async/structured concurrency implementation;
- channels;
- public dynamic dispatch;
- public C/Mojo FFI surface;
- custom allocator syntax;
- regions;
- GPU/device language surface;
- broad cross-target support;
- self-hosting for its own sake;
- package registry;
- reflection/macros/general comptime;
- associated-type syntax finalization;
- user-written lifetime syntax;
- a broad source-level effect calculus.

They remain valid later work, but implementing them now would increase semantic surface faster than the compiler can validate its core.

## Surface choices that must remain open

Codex/implementers should not settle these incidentally:

- exact public multi-source dependency syntax (`from ...` is only a candidate);
- `MutSpan` name/representation;
- whether some stored direct `borrow T` forms ever become legal versus always using `Ref`/`MutRef`;
- associated-type syntax;
- final borrowing-iteration protocol;
- mutation call-site marker (`sort(items)` versus a hypothetical `sort(mut items)`);
- final public name/namespace for the blocking-offload operation;
- whether completion-order task-group retrieval is ever added and, if so, its explicit nondeterminism/failure contract;
- `no_trap` spelling and whether it becomes an attribute;
- raw-pointer provenance API names;
- exposed-address representation;
- final physical/MMIO address wrapper APIs;
- interrupt ABI spelling.

If implementation reaches one of these boundaries, add a focused design fixture or research note rather than choosing a convenient syntax locally.

## Documentation consistency task

Normative and later-profile examples must match current canonical syntax.

Two stale references remain in older broad review material:

- `docs/spec/syntax.md` has a later-profile dynamic-dispatch example that calls `emit(logger[], "started")` even though that same file defines `.value`/explicit APIs and rejects empty postfix dereference;
- `docs/design-review.md` still contains an older composition-matrix row describing empty `[]` as a compiler-known dereference.

These are documentation drift, not open semantics. When those large documents are next rewritten, make both references match the canonical rule in `docs/spec/syntax.md`: empty postfix `[]` is not dereference syntax. Add documentation/example validation so removed syntax cannot remain as training material for humans or agents.

Do not use this doc fix as a reason to reopen the settled removal of empty-postfix dereference.

## Recommended first Codex work sequence

A fresh implementation session should start by reading, in this order:

1. `README.md`;
2. `docs/constitution.md`;
3. `docs/roadmap.md`;
4. `docs/spec/compiler-semantics.md`;
5. `docs/spec/memory.md`;
6. `docs/spec/errors-and-effects.md`;
7. this file.

Then inspect current source/tests before modifying anything.

Implementation order:

1. identify the next missing general-v0 workload family that still bypasses or cannot lower through canonical KIR;
2. add the smallest KIR semantic widening required;
3. add validation/execution/backend support for that operation family;
4. add positive, negative, ownership/cleanup, and diagnostic tests;
5. add interpreter/native parity where the native subset supports the family;
6. remove any superseded source-shape shortcut;
7. rerun the full existing gate before widening again.

Prefer vertical slices over implementing many AST features without executable semantic convergence.

## Definition of ready for broader implementation

The design is sufficiently specified for Codex to proceed when all of the following are true:

- the next work item can be selected from existing general-v0 gates without inventing a new language feature;
- KIR remains the single semantic execution boundary;
- unresolved post-v0 questions are documented and isolated;
- systems/kernel requirements have a validation plan rather than contaminating v0;
- agent ergonomics has a compiler/tooling plan rather than a second syntax;
- the implementer knows which choices are explicitly not authorized to settle ad hoc.

Those conditions are now met on this branch.
