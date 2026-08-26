# Kero language design review — 2026-08-26

Status: design-review record. This document does not widen `general-program-v0` or commit deferred surface syntax.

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

The strongest unresolved issues are in deferred profiles rather than the v0 core. Two parts of the current concurrency proposal should remain explicitly unsettled before that profile is promoted: dynamic task-group results and blocking-work isolation.

## What remains strong

### Ownership and dependent values

The current ownership UX is still the best working balance found for Kero:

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

### Stored ownership

Stored ownership remains simple enough for v0. Fields own by default; compiler-known views are the current narrow exception. The dependent-values work already provides the correct path to user-defined stored views without turning every aggregate into a lifetime-parameterized type.

Do not broaden stored `borrow` syntax now. Validate `Ref`/`MutRef`-style first-class views and dependency propagation first.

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

## Deferred design correction 1: task groups must not be resultless-only

The current concurrency proposal models the dynamic nursery as `TaskGroup[E]` and requires every child to return `()!E`.

That is sufficient for side-effect-only fan-out but too narrow as the only dynamic structured-concurrency primitive. A normal workload needs to launch a runtime-determined number of children and recover their owned results without introducing a channel or shared mutable collection solely as a result transport mechanism.

Swift's task group is parameterized by a child result type and can retrieve completed child results while preserving structured lifetime: <https://developer.apple.com/documentation/swift/taskgroup>.

### Required semantic direction

Before Kero's concurrency profile stabilizes, generalize the task-group model so a child may produce an owned result type `T` as well as error `E`.

The exact source API remains open. Candidate shapes include a result-parameterized `TaskGroup[T, E]` with one or both of:

- completion-order retrieval for streaming/incremental reduction;
- an explicit collect operation, potentially with a deterministic order contract.

Do not choose `next`, `collect`, iterator syntax, or ordering rules incidentally during implementation.

The design must answer explicitly:

1. who owns a successful child result before the parent retrieves it;
2. what happens to buffered successful results if another child fails;
3. whether retrieval order is completion order, creation order, or API-specific;
4. how affine/non-`Copy` results transfer to the parent;
5. how cancellation and result teardown interact;
6. how the existing deterministic causal-error rule composes with result retrieval;
7. whether a resultless group is simply `T = ()` rather than a separate primitive.

A channel remains the right abstraction when the workload actually needs a producer/consumer stream, bounded buffering, or backpressure. It should not be mandatory just to return values from structured children.

## Deferred design correction 2: isolate blocking work instead of infecting the parent effect

The current concurrency proposal says a blocking child may be spawned only if the enclosing callable also declares `blocking`, even when the runtime schedules that child on another worker.

That conflates two different properties:

- code that can block the executor thread currently running it; and
- an async caller that suspends while work executes in a domain where blocking is explicitly permitted.

Tokio makes this distinction directly: `spawn_blocking` runs the closure on a thread where blocking is acceptable because executing such blocking work in an ordinary async future can prevent executor progress: <https://docs.rs/tokio/latest/tokio/task/fn.spawn_blocking.html>.

### Required semantic direction

Ordinary async/task-group children should remain non-blocking unless the selected executor contract explicitly permits blocking there.

Blocking work should cross an explicit runtime/provider boundary into a blocking-capable execution domain. From the async caller's perspective, waiting for that offloaded work is suspension, not host-thread blocking, so a correct offload should not force the enclosing async callable to acquire a `blocking` effect merely because the worker operation itself is blocking.

Do not commit the spelling or scheduler API yet. The profile should first define:

- the semantic distinction between `may_block_current_executor_thread` and `may_suspend`;
- ownership transfer into and out of blocking work;
- cancellation behavior for work that cannot be force-killed safely;
- boundedness/admission control for blocking workers;
- provider guarantees needed for a checked non-blocking caller contract;
- treatment of long-lived blocking work versus bounded blocking calls.

This matters directly for servers, databases, infrastructure daemons, and foreign libraries with synchronous APIs, but it is a general concurrency requirement rather than an Archon-specific feature.

## Cancellation: keep observation explicit

The current cooperative-cancellation direction remains good. A cancellation request must never asynchronously destroy a stack or skip affine cleanup.

Preserve one additional rule during concurrency design: structural propagation may be runtime-managed, but portable user code should not gain a hidden ambient cancellation dependency by accident. Cancellation observation should occur through an explicit `Cancellation` value or through a narrowly specified runtime primitive whose contract is visible in the API.

Cancellation-aware operations must document ownership outcomes: untouched input, returned uncommitted input, or a visible completed prefix. No cancellation path may silently lose an affine value.

## Negative guarantees: use one internal framework, not a broad effect language

`@no_alloc` is the correct precedent for later `no_trap`, `no_block`, and `no_suspend` guarantees.

Internally, the compiler should represent these as independent callable properties rather than one source-level algebraic effect row. A useful analysis state for each property is conceptually:

- proven absent;
- may occur;
- conditional on generic/callee/provider facts;
- unknown because a boundary lacks a checked contract.

Only guarantees callers need as stable API promises should require source spelling. Ordinary code should receive inferred/queryable summaries.

For `no_trap`, frontend/KIR proof must be authoritative. A bounds check, overflow operation, cast, assertion, or provider call is potentially trapping unless Kero's semantic analysis proves the trap impossible or the boundary supplies a checked guarantee. Backend optimism alone must not satisfy a source-level `no_trap` contract.

## Human and agent ergonomics

No separate agent syntax is warranted.

Keep the current experiment open on whether mutable calls should carry a call-site `mut` marker. The recurring source cost is real, and compiler/LSP semantic queries may already make mutation sufficiently visible. Decide from matched human/agent repair and review tasks rather than taste.

The higher-value ergonomic work remains:

- deterministic formatting;
- stable structured diagnostic codes and related spans;
- machine-applicable fix-its where the repair is unambiguous;
- ownership/dependency/effect queries;
- source-to-KIR inspection;
- executable normative examples and a repair corpus.

## Archon and kernel impact

Nothing in the current Archon or kernel work materially changes Kero's core language design.

Archon strengthens the need to eventually validate structured concurrency, cancellation, bounded queues/backpressure, stable provider/FFI boundaries, long-running resource ownership, and observability. It does not justify Archon-specific language concepts.

The kernel strengthens the need to validate freestanding output, raw-pointer provenance, initialization state, volatile/MMIO, atomics/fences, ABI/layout, narrow assembly/intrinsics, and critical-context negative guarantees. It does not justify a kernel dialect or putting Kero on the kernel critical path.

## Prioritized sequence

### P0 — unchanged

Finish general-program-v0 canonical semantic convergence through one validated KIR artifact. Do not widen source syntax for this review.

### P1 — unchanged

Improve canonical formatting, diagnostics, fix-its, semantic queries, source origins, conformance, and executable documentation.

### P2 — dependent values

Continue dependency-set/projection research and prepare compiler data structures without committing public multi-source syntax. Co-design borrowing iteration and associated types with the acceptance corpus already in `dependent-values.md`.

### P2c — concurrency semantics before implementation

Before implementing the deferred concurrency profile, run focused design fixtures for:

1. dynamic fan-out returning affine child results;
2. completion-order reduction versus deterministic collection;
3. child failure after some successful results exist;
4. cancellation while a child owns affine resources;
5. bounded channel backpressure;
6. ordinary non-blocking task-group work;
7. explicit offload of a synchronous blocking provider call;
8. non-cooperative blocking work during cancellation/shutdown;
9. long-lived service/supervisor scopes without detached safe tasks.

Do not implement the current resultless-only/blocking-propagation details merely because they are already written in the proposal.

### P3 — systems/freestanding and FFI

Continue the existing validation track. Add `no_trap` only after its operation set, provider contract, generic composition, and diagnostics are demonstrated. Stabilize C ABI/foreign ownership before promising richer direct interop.

## Public documentation actions from this review

No general-v0 normative syntax change is justified.

The current public concurrency specification remains a later-profile proposal, but these two details should be treated as unresolved until the focused fixtures settle them:

- `TaskGroup[E]` / `()!E` as the only dynamic nursery shape;
- transitive `blocking` on an async parent merely because correctly offloaded child work blocks elsewhere.

Future edits to `docs/spec/concurrency.md` should incorporate the semantic conclusions above before that profile is promoted.

No private coordination update is required: the existing private brief/plan already keep general-v0/KIR first and concurrency/FFI/systems work evidence-gated.
