# Kero language design review — 2026-08-26

Status: design-review record. This document does not widen `general-program-v0`. The concurrency corrections identified by this review are incorporated into the later-profile proposal in `docs/spec/concurrency.md`.

## Verdict

Kero's current core language direction remains sound. The recent Archon redesign and kernel work do not justify a core redesign and do not justify moving Kero onto either project's critical path.

Keep the current general-program-v0 contract:

- affine ownership;
- shared borrowing by default at parameter boundaries;
- explicit exclusive access and ownership transfer;
- deterministic cleanup;
- typed `Result` / `Optional` and explicit `?` propagation;
- no tracing GC or hidden reference-counting fallback;
- visible owning allocation plus verified `@no_alloc`;
- no user-written lifetime/origin syntax in ordinary v0 code;
- narrow unsafe/provider boundaries;
- one frontend-produced validated Kero-owned KIR artifact consumed by downstream execution/backend paths.

The strongest weaknesses found were in the deferred concurrency proposal rather than the v0 core. They have now been corrected semantically without adding concurrency to the current implementation critical path.

## What remains strong

### Ownership and dependent values

The current ownership UX remains the best working balance found for Kero:

- ordinary parameters borrow;
- `mut` means exclusive access;
- `owned` means transfer;
- `consume(place)` makes destructive named call arguments visible;
- local lifetimes remain compiler-inferred.

Do not add Rust-style lifetime parameters to ordinary source.

The post-v0 dependent-values direction should remain the preferred route for zero-copy abstraction: internal dependency sets, structural propagation through aggregates, first-class zero-cost view types such as `Ref`, `MutRef`, `Span`, and an exclusive span form, with a public dependency clause only for genuinely ambiguous multi-source results.

Recent language work reinforces this direction rather than contradicting it:

- Mojo models origins as symbolic compile-time values, normally hidden from application source, including unions and interior origins, and erases them before ordinary lowering: <https://github.com/modular/modular/blob/main/mojo/proposals/origin-design.md>
- Swift's `Ref` / `MutableRef` work makes safe first-class references possible without requiring reference-counted boxes: <https://github.com/swiftlang/swift-evolution/blob/main/proposals/0519-ref-mutableref-types.md>
- Swift's `Iterable` work explicitly tackles borrowing iteration, noncopyable elements, and iterator/result lifetime dependencies: <https://github.com/swiftlang/swift-evolution/blob/main/proposals/0516-borrowing-sequence.md>
- Rust's Polonius Alpha continues the pattern of moving more borrow reasoning into flow-sensitive compiler analysis so sound programs need less source restructuring: <https://blog.rust-lang.org/2026/08/04/enabling-polonius-alpha-on-nighty/>

The lesson is not to copy any one language's syntax. It is to keep proof machinery in the compiler when the public relationship is unambiguous.

Stored ownership also remains simple enough for v0. Fields own by default; compiler-known views are the current narrow exception. Do not broaden stored `borrow` syntax now. Validate `Ref`/`MutRef`-style first-class views and dependency propagation first.

### Errors and cleanup

`Result`, `Optional`, `?`, synchronous non-fallible `Drop`, and unconditional `defer` remain coherent.

Keep cleanup that can fail, block, or suspend as explicit ordinary control flow. Do not add exception-only cleanup or async destructors to solve cases that can be represented as explicit close/commit/join operations.

### KIR boundary

KIR remains correctly placed after name/type/ownership/borrow/effect analysis and before interpreter/native/provider lowering.

Do not move lifetime solving, ownership validity, or source-language effect inference into a backend IR. Validated KIR should retain only the semantic facts downstream consumers actually need, such as source-to-result dependency contracts, no-alias conclusions, effect guarantees, unsafe/provider obligations, and source origins.

KIR is a convergence boundary, not a target optimizer IR and not a second authoring language.

### Raw-pointer provenance and FFI direction

The current raw-pointer research is also sound: an integer address is not access provenance, provenance-preserving pointer operations should be distinct from explicit address exposure/reconstruction, and safe views must be rebuilt through audited boundaries.

For interoperability, prefer stable C-compatible ABI/layout contracts and versioned provider/generated bridges. Kero should not promise native Rust ABI stability or let Mojo/KGEN semantics leak into the portable language contract.

## Corrected concurrency decision 1: resultful task groups

The previous proposal modeled the only dynamic nursery as `TaskGroup[E]` with every child returning `()!E`. That was too narrow: normal structured fan-out must be able to return owned results without requiring a channel or shared mutable collection solely as a transport workaround.

Swift's task group is parameterized by a child result type and demonstrates the underlying need: <https://developer.apple.com/documentation/swift/taskgroup>. Kero does not copy Swift's completion-order API because scheduler-dependent ordering is not needed for the first profile.

The corrected proposal uses `TaskGroup[T, E]`:

- `T` is the homogeneous successful child result type;
- `E` is the group error type;
- `TaskGroup[(), E]` is the resultless case;
- the group owns each successful `T` when a child completes;
- `collect()` waits for all children and transfers results in deterministic creation order;
- `join()` exists only for `TaskGroup[(), E]`;
- no completion-order `next()`/iterator is included in the first profile.

A resultful group deliberately has no generic result-discarding `join()`. If values are not needed, the child should return `()`. If a caller later chooses to discard collected values, Kero's ordinary explicit discard rule already expresses that. This avoids a concurrency-specific must-use exception and avoids making ownership destruction look like an ordinary wait operation.

Child results preserve normal ownership and provenance. `T` must be transferable (`Send`), and a dependent result must preserve its source anchors across the worker-to-parent boundary. A first concurrency implementation may conservatively require dependency-free results until generalized dependent values are implemented; it may not erase provenance or insert a copy to make a result transferable.

## Corrected concurrency decision 2: group failure is precise, not falsely deterministic

A child domain error requests cooperative cancellation of siblings. If multiple children ultimately return non-cancellation errors, the group chooses the lowest creation index among those returned errors.

That is a deterministic arbitration rule for a fixed set of observed failures, but cooperative cancellation means the set itself can depend on scheduling: one execution may reach a domain failure before cancellation while another observes cancellation first. Kero should state that explicitly rather than claim schedule-independent error identity.

When an application needs deterministic per-child error aggregation, domain failure should be returned as ordinary child data—for example `Result[U, DomainError]` as `T`—and collected in creation order. Group-level `E` is then reserved for failures that should cancel the nursery.

On group failure, retained successful results are dropped deterministically after all children settle; `collect()` never returns a partial list alongside `Err(E)`. Streaming partial results remain a channel use case.

## Corrected concurrency decision 3: structured tasks do not extend lexical borrows

A task group's lifetime does not silently extend the lexical lifetime of a local binding captured by a child.

In particular, a child started inside a loop may not borrow an iteration-local binding past the end of that iteration merely because the group joins later. The child may copy or move the per-iteration value if its type permits that. Otherwise it should borrow a stable outer source and copy an index/key into the child.

This keeps structured concurrency consistent with the existing closure rule: every loop iteration has a fresh binding, but ordinary borrow escape bounds still apply. No task-specific lifetime extension is introduced.

## Corrected concurrency decision 4: blocking is not suspension

The previous proposal propagated `blocking` from a task-group child to its async parent even when the runtime might schedule that child elsewhere. That conflated two independent properties:

- direct code can block the execution thread currently running it;
- an async caller can suspend while work runs in another execution domain.

Tokio's `spawn_blocking` is useful prior art for the distinction: blocking work runs on a thread where blocking is acceptable rather than occupying an ordinary async executor worker: <https://docs.rs/tokio/latest/tokio/task/fn.spawn_blocking.html>.

The corrected Kero rule is:

- `blocking` means direct execution may synchronously occupy the current execution thread in a way that can impede executor progress;
- ordinary `TaskGroup.spawn` accepts only non-blocking children;
- `async let` remains executor-local, so a blocking child propagates `blocking` to its enclosing callable;
- synchronous blocking work may cross an explicit compiler-known runtime/provider offload boundary;
- correctly offloaded work executes in a blocking-capable domain, so waiting for it is suspension for the caller and does not propagate the worker's `blocking` effect to that caller;
- the boundary must provide checked execution-domain, bounded-admission, ownership, cancellation, and shutdown guarantees.

Once synchronous offloaded work starts, safe Kero never force-kills the worker or skips cleanup. A non-cooperative operation can therefore delay structured cancellation and shutdown until it returns. Long-lived blocking loops or persistent foreign workers need a separate managed thread/service lifecycle rather than occupying the bounded offload facility indefinitely.

The exact public spelling/namespace of the offload operation remains open because that is an API-design choice, not a semantic gap.

## Cancellation and negative guarantees

The cooperative-cancellation direction remains good. A cancellation request must never asynchronously destroy a stack or skip affine cleanup. Structural propagation may be runtime-managed, but user-visible cancellation observation remains explicit through a `Cancellation` value or another narrowly specified API contract.

Cancellation-aware operations must document ownership outcomes: untouched input, returned uncommitted input, or a visible completed prefix. No cancellation path may silently lose an affine value.

`@no_alloc` remains the correct precedent for later `no_trap`, `no_block`, and `no_suspend` guarantees. These should be independent compiler properties, not one source-level effect row. A useful analysis state for each property is conceptually:

- proven absent;
- may occur;
- conditional on generic/callee/provider facts;
- unknown because a boundary lacks a checked contract.

Only guarantees callers need as stable API promises should require source spelling. Ordinary code should receive inferred/queryable summaries. `no_block` and `no_suspend` must remain distinct: correct blocking offload is a direct example of a caller that may suspend while being proven not to block its executor thread.

## Human and agent ergonomics

No separate agent syntax is warranted.

Keep the current experiment open on whether mutable calls should carry a call-site `mut` marker. The recurring source cost is real, and compiler/LSP semantic queries may already make mutation sufficiently visible. Decide from matched human/agent repair and review tasks rather than taste.

The higher-value ergonomic work remains deterministic formatting, stable structured diagnostics, machine-applicable fix-its, ownership/dependency/effect queries, source-to-KIR inspection, executable normative examples, and a repair corpus.

## Archon and kernel impact

Nothing in the current Archon or kernel work materially changes Kero's core language design.

Archon strengthens the need to eventually validate structured concurrency, cancellation, bounded queues/backpressure, blocking-provider isolation, stable provider/FFI boundaries, long-running resource ownership, and observability. It does not justify Archon-specific language concepts.

The kernel strengthens the need to validate freestanding output, raw-pointer provenance, initialization state, volatile/MMIO, atomics/fences, ABI/layout, narrow assembly/intrinsics, and critical-context negative guarantees. It does not justify a kernel dialect or putting Kero on the kernel critical path.

## Prioritized sequence

### P0 — unchanged

Finish general-program-v0 canonical semantic convergence through one validated KIR artifact. Do not widen v0 source syntax for this review.

### P1 — unchanged

Improve canonical formatting, diagnostics, fix-its, semantic queries, source origins, conformance, and executable documentation.

### P2 — dependent values

Continue dependency-set/projection research and prepare compiler data structures without committing public multi-source syntax. Co-design borrowing iteration and associated types with the acceptance corpus already in `dependent-values.md`.

### P2c — concurrency fixtures before implementation

Before implementing the deferred concurrency profile, validate resultful fan-out, creation-order collection, unit-only join, dependent-result transfer, cancellation-sensitive group failure, deterministic per-child error aggregation, lexical loop capture bounds, retained-result teardown, channel commit points/backpressure, blocking-child rejection, bounded blocking offload, and non-cooperative shutdown.

Completion-order task-group iteration, detached tasks, actors, `select`, MPMC channels, and long-lived service-thread syntax remain separate evidence-gated features.

### P3 — systems/freestanding and FFI

Continue the existing validation track. Add `no_trap` only after its operation set, provider contract, generic composition, and diagnostics are demonstrated. Stabilize C ABI/foreign ownership before promising richer direct interop.

## Documentation actions from this review

Completed on the review branch:

- `docs/spec/concurrency.md` now uses resultful `TaskGroup[T, E]`, creation-order collection, unit-only `join()`, explicit result/provenance transfer, precise cancellation-sensitive error arbitration, lexical capture bounds, and non-blocking ordinary task groups;
- `docs/spec/concurrency.md` now specifies the semantic contract for checked blocking offload and separates it from long-lived blocking services;
- `docs/spec/errors-and-effects.md` now defines blocking and suspension as independent later-profile properties and states that checked offload does not erase an unknown provider contract;
- `docs/research/implementation-priorities.md` now includes focused concurrency validation fixtures and keeps implementation deferred behind general-v0 work.

Two pre-existing stale empty-postfix-dereference references remain in large older documents (`docs/spec/syntax.md` example and `docs/design-review.md` composition row). They contradict the canonical rule already present in `docs/spec/syntax.md` and are documentation drift, not open semantics. They should be mechanically corrected when those documents are next rewritten and covered by doc-example validation.

No private coordination update is required: the existing private brief/plan already keep general-v0/KIR first and concurrency/FFI/systems work evidence-gated.
