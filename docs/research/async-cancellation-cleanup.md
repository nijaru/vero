# Async cancellation, supervision, and cleanup refinement

Status: **active vNext design direction**. This document refines and, where it
conflicts, supersedes `async-concurrency-reset.md`.

The direct-style async reset remains correct: `await f()` executes `f` as part
of the current task, while `spawn` creates concurrent child work. The remaining
question is how cancellation, timeout, cleanup, and child failure should compose
without recreating Go-style context plumbing or Swift/Kotlin-style hidden error
loss.

## Decision summary

Kero should use these rules:

1. cancellation is inherited **task execution state**, not an ordinary parameter
   threaded through every async API;
2. cancellation remains cooperative: a request never asynchronously destroys a
   frame or skips deterministic cleanup;
3. source explicitly observes cancellation through current-task checks or
   cancellation-aware operations;
4. ordinary cancellation observation returns/propagates an ordinary typed
   `Cancelled`-compatible error; cancellation is not a hidden second exception
   channel;
5. explicit cancellation handles/scopes exist only when code must create,
   combine, shield, bridge, or externally trigger cancellation;
6. timeouts/deadlines are structured cancellation scopes, not context values
   passed through every signature;
7. `defer` may contain `await` inside an async function; the compiler awaits the
   deferred cleanup at scope exit;
8. deferred cleanup remains **non-fallible as a cleanup action**. Cleanup whose
   failure must affect the result is explicit ordinary awaited control flow;
9. cancellation-sensitive cleanup can use an explicit cancellation shield;
10. default task groups are fail-fast and structured; a separate supervisor
    policy supports independent sibling failure without unstructured lifetime;
11. every spawned result/error must be observed or explicitly aggregated — Kero
    does not silently discard child errors;
12. ambient task state is kept intentionally small. Cancellation/deadline/
    scheduler control is not a general dependency-injection dictionary;
13. async recursion and dynamic frames have explicit storage/allocation rules;
14. `Drop` stays synchronous and non-fallible.

## Why cancellation should not be an explicit parameter everywhere

The previous reset used examples like:

```text
async fn copy(cancel: Cancellation, source: Source, sink: Sink) -> ...
```

That is mechanically explicit, but it recreates a well-known API burden.

Go's `context.Context` is intentionally propagated through every call boundary
that participates in cancellation/deadlines. The Go documentation recommends
passing it explicitly, generally as the first parameter. The model is useful,
but over time `Context` also became a carrier for request-scoped values and a
pervasive signature concern.

Kero already has a stronger semantic fact: every async function executes **inside
one current task**. Cancellation belongs to that task's execution control state.
Threading an additional value through every function duplicates information the
runtime/compiler already knows and invites it to become an ambient value bag.

Swift structured concurrency independently uses task cancellation state rather
than a cancellation token parameter on every async call. Cancellation marks the
task and operations explicitly check/observe it; merely reaching `await` does
not secretly throw.

References:
- <https://github.com/swiftlang/swift-evolution/blob/main/proposals/0304-structured-concurrency.md>
- <https://pkg.go.dev/context>

## 1. Current-task cancellation state

Every Kero task has a cancellation-request state established by its owning
structured scope/runtime.

Conceptual APIs:

```text
Task.is_cancelled() -> Bool
Task.check_cancelled() -> Result[(), Cancelled]
```

Exact namespace/spelling remains open.

These APIs query the **current task**. They do not accept or expose a raw global
mutable runtime handle.

A cancellation request by itself does not:

- throw;
- unwind;
- skip instructions;
- destroy locals;
- abort a blocking foreign call;
- force an `await` to fail.

The task changes control flow only when an explicit operation observes the
request.

This keeps cancellation cooperative and makes side-effect boundaries reviewable.

## 2. Cancellation-aware operations

An operation such as asynchronous I/O may specify that it observes current-task
cancellation:

```text
let bytes = await socket.read(buffer)?
```

Its public error contract includes or can coherently convert `Cancelled`.

The operation documents the ownership/side-effect state at cancellation:

- input untouched;
- transferred value returned/recovered;
- visible prefix may have completed;
- operation is atomic with respect to cancellation and therefore finishes before
  returning.

A cancellation point may never silently lose an affine resource.

This is ordinary typed failure. Kero does not introduce a magical cancellation
exception that can emerge from any suspension point regardless of the declared
error type.

## 3. Explicit cancellation scopes and handles

First-class cancellation objects are still useful, but at **control
boundaries**, not every leaf API.

Use cases:

- external code must cancel a long-lived operation;
- combine several cancellation sources;
- child scope should be cancelled independently of parent;
- bridge a C/OS/runtime cancellation primitive;
- install a timeout/deadline;
- temporarily shield cleanup from cancellation observation.

Conceptually:

```text
let scope = CancelScope.new()
spawn in scope ...
scope.cancel()
```

or a lexical form/library helper.

A function that merely responds to its current task's cancellation does not need
`Cancellation` in its signature.

## 4. Parent/child propagation

A structured child inherits cancellation from the parent scope by default.

When a parent is cancelled:

1. the parent's current task state records the request;
2. child scopes receive the corresponding request according to their scope
   policy;
3. each task continues until it reaches an operation/check that observes it;
4. the owning scope still waits for children before dependent parent storage is
   destroyed.

This preserves the lifetime tree independently of how quickly individual tasks
cooperate.

## 5. Cancellation shields

Cleanup sometimes needs to run even though the enclosing task is already
cancelled. Starting an unstructured fresh task merely to escape cancellation is
the wrong abstraction: it changes scheduling/lifetime semantics to solve an
observation-policy problem.

Kero should provide an explicit lexical **cancellation shield**.

Conceptual form:

```text
cancellation shield:
    await resource.close()
```

or a standard helper such as `Task.with_cancellation_shield(...)`.

Inside a shield:

- the underlying task remains cancelled;
- ordinary current-context cancellation checks report “not observable here”;
- cancellation-aware child operations likewise do not observe the outer request
  through that scope;
- after leaving the shield, the original cancellation remains requested;
- a separately initiated inner cancellation source can still be modeled
  explicitly if needed.

Swift 6.4's SE-0504 cancellation shields are useful evidence for this exact
problem and explicitly pair with async cleanup.

Reference:
- <https://github.com/swiftlang/swift-evolution/blob/main/proposals/0504-task-cancellation-shields.md>

Kero should validate whether child tasks spawned inside a shield inherit the
shield or require an explicit scope policy. The default should preserve lexical
reasoning and avoid accidentally creating long-lived cancellation-immune work.

## 6. Async `defer`

Kero should allow `await` inside a `defer` body when the enclosing function is
async.

Example:

```text
async fn use_connection(...) -> Result[Output, Error]:
    let conn = await connect()?
    defer:
        await conn.close()

    await work(conn)
```

The compiler records the deferred action and, on every normal exit of the scope,
executes/awaits it in LIFO order before later destruction proceeds.

Swift accepted this model in SE-0493 after years of users needing awkward
manual cleanup patterns; that is useful evidence to solve it before Kero freezes
synchronous-only `defer`.

Reference:
- <https://github.com/swiftlang/swift-evolution/blob/main/proposals/0493-defer-async.md>

### Why this is not async `Drop`

A `defer` belongs to a known lexical async scope whose compiler-generated exit
path can suspend. A destructor may run in arbitrary synchronous contexts,
including collection cleanup, error paths, FFI, and freestanding code.

Therefore:

- `Drop` stays synchronous/non-fallible;
- async `defer` is permitted only in async contexts;
- structured task-scope epilogues may suspend;
- types requiring externally visible async shutdown expose an explicit async
  close/shutdown operation, usually scheduled through `defer` at the owning
  scope.

## 7. Deferred cleanup is non-fallible

Kero's existing cleanup philosophy remains valuable: implicit cleanup should not
create a second hidden result arbitration system.

Therefore a deferred action must complete with `()` and cannot use `?` to cause a
new enclosing return error.

If close/commit/shutdown failure is semantically important, write it explicitly:

```text
let result = await do_work(...)
let close_result = await conn.close()
combine_results(result, close_result)
```

or use an owning transaction/guard abstraction whose API explicitly defines the
result policy.

A deferred cleanup may internally catch/log/record a cleanup failure if the
resource's contract defines that as acceptable, but Kero will not guess whether
a cleanup error should replace an existing parent error.

This is stricter than many exception-based languages and preserves one visible
failure model.

## 8. Cleanup under cancellation

Async defer normally executes in the current task context and therefore can see
that the task was cancelled.

Necessary cleanup that must not short-circuit uses a shield explicitly:

```text
defer:
    cancellation shield:
        await resource.close()
```

This mirrors the problem Swift's SE-0493/SE-0504 combination was created to
solve: cleanup in a cancelled task can itself immediately observe cancellation
and fail to run unless observation is temporarily shielded.

Kero should not automatically shield every defer. Some cleanup operations may
want cancellation-aware bounded behavior. The source/API chooses.

## 9. Timeouts and deadlines

Timeouts/deadlines are structured cancellation controls, not values passed down
through every API parameter.

Conceptual API:

```text
let result = await with_timeout(5.seconds):
    fetch_document()
```

or `with_deadline(instant)`.

The scope races the operation against the timer internally, requests
cancellation on expiration, joins/settles structured children, and returns a
typed timeout/cancel result according to its declared API.

Swift's 2026 deadline proposal demonstrates that deadlines compose naturally
with structured cancellation and shields when the task tree is already the
control unit.

Reference:
- <https://github.com/swiftlang/swift-evolution/blob/main/proposals/0526-deadline.md>

Kero should not put deadline values into a generic task-local dictionary exposed
to arbitrary code.

## 10. Task-local state is intentionally not general dependency injection

Kero may need small runtime-owned task metadata for:

- cancellation state;
- executor/scheduler bookkeeping;
- structured parent/child relationship;
- diagnostics/tracing correlation implemented by runtime tooling.

Do not turn this into a language-level arbitrary `TaskLocal[T]` facility as the
normal way to pass filesystems, loggers, auth, transactions, or application
configuration.

Those remain ordinary explicit typed dependencies or owned context structs.

This avoids reproducing the “context value bag” problem and preserves local API
authority reasoning.

If a future tracing/profiling API needs inheritable metadata, it should be a
narrow runtime facility with explicit cost and non-authority semantics.

## 11. Default fail-fast task groups

For a set of children contributing to one computation, default behavior should
be fail-fast:

- first causal child failure requests sibling cancellation;
- parent scope waits for all children to settle;
- deterministic arbitration selects the primary failure when multiple children
  independently fail before observing cancellation;
- cancellation-observation errors do not replace the original causal failure.

The previous “lowest creation index” rule remains a good deterministic default
when several independent failures race.

No child error disappears merely because the group scope ended.

## 12. Supervisor groups are a distinct policy

Some workloads need sibling failures to remain independent:

- fetch several optional sources;
- background service set where one restart does not kill all siblings;
- fan-out where partial results are expected.

Kotlin's `supervisorScope` is useful prior art: parent cancellation still
propagates and the scope still waits for all children, but one child's failure
does not automatically cancel siblings.

Reference:
- <https://kotlinlang.org/api/kotlinx.coroutines/kotlinx-coroutines-core/kotlinx.coroutines/supervisor-scope.html>

Kero should represent this as an explicit **scope policy/type**, not a flag hidden
inside ordinary spawn calls.

Conceptually:

```text
with SupervisorGroup[Error] as group:
    ...
    let outcomes = await group.join_all()
```

Every child outcome must be collected/consumed. A supervisor must not reproduce
Kotlin/Swift situations where a launched child can fail and its error is merely
logged/unhandled/discarded depending on task primitive.

## 13. Spawn handles are must-use

An explicitly spawned child is an affine must-use result/handle.

Safe code must do one of:

- await/consume its result;
- transfer it into a structured group/supervisor that owns outcome collection;
- transfer ownership to a longer-lived explicit supervisor/service domain.

Dropping a started child handle without an owner is a compile error.

This is stronger than mainstream async libraries and intentional. Hidden child
errors and accidental orphan work are exactly what structured concurrency is
meant to prevent.

## 14. Spawn capacity and backpressure

Concurrency resources are finite. Kero should not define `spawn` as magically
infallible/unbounded.

A hosted default runtime may allocate a child frame and queue it; allocation
failure follows the normal allocation contract. Systems runtimes may provide
fixed-capacity task storage.

Useful explicit forms include:

- ordinary `spawn`: runtime-backed allocation/capacity, trap-on-allocation-failure
  consistent with normal infallible allocation;
- `try_spawn`: recoverable `AllocError`/capacity failure, returning ownership of
  the unstarted work if needed;
- bounded group spawn that can **await capacity** as an explicit backpressure
  point;
- fixed/static task slots for `@no_alloc` systems profiles.

A task group should not silently queue an unbounded number of children when the
program intended bounded concurrency.

## 15. Async recursion

Direct-style async does not make recursive continuation storage disappear.

Kero must classify recursive async call cycles:

### Statically bounded recursion

If a const/static bound is known, frame storage can be planned accordingly.

### Runtime-unbounded recursion that may suspend

This requires a runtime storage strategy such as:

- segmented/growing continuation stack;
- explicit heap frame chain;
- user-provided arena;
- transformation to an explicit work stack.

The allocation/capacity effect is visible. `@no_alloc` rejects an unbounded
suspending recursive cycle unless the selected runtime/provider supplies bounded
preallocated storage and proves the limit.

The compiler should diagnose the recursive async call cycle and name the storage
consequence rather than later stack-overflow unpredictably.

## 16. Cancellation and blocking foreign calls

Cooperative cancellation cannot preempt a blocking C syscall/library call that
provides no cancellation mechanism.

Such an adapter declares its `blocking` behavior. The runtime may move it to a
blocking worker pool, use an OS cancellation primitive if safely available, or
simply wait.

Kero source must not promise timely task cancellation merely because the caller
requested cancellation.

A foreign operation with cancellable OS semantics should expose a typed adapter
that maps those semantics into the Kero task cancellation contract.

## 17. Long-lived services

The earlier Supervisor/ServiceGroup direction remains:

```text
let services = Supervisor.new(...)
services.spawn(...)
...
await services.shutdown()
```

The supervisor is an owned lifetime domain. It is not a safe detach token.
Shutdown requests cancellation/stopping according to service policy and joins or
otherwise settles every owned child before the supervisor's deterministic
lifetime ends.

A process-runtime root supervisor may live for the program lifetime, but the
ownership remains explicit and inspectable.

## 18. KIR/effect facts

Async KIR/API metadata should record:

- may suspend;
- spawn/concurrency points;
- child scope policy (fail-fast/supervisor/local/transferable);
- frame storage requirement/strategy;
- possible allocation/capacity wait;
- cancellation observation points;
- cancellation shield scopes;
- async defer/structured epilogues;
- blocking foreign/provider calls;
- ownership transferred to spawned children;
- must-observe child outcome obligations.

This lets `@no_alloc`, `@no_block`, critical-context checks, agents, and cost
reports reason about async code without reverse-engineering source.

## 19. Acceptance tests

Add these to the prior async acceptance suite:

1. nested async calls with no cancellation parameter and inherited task
   cancellation;
2. cancellation request ignored until explicit check;
3. cancellation-aware I/O preserving affine buffer ownership;
4. timeout implemented as structured cancellation;
5. async defer on success/error/cancellation exit;
6. shielded async cleanup runs after cancellation;
7. non-shielded cleanup intentionally observes cancellation;
8. deferred fallible cleanup rejected from using `?` as hidden result override;
9. explicit close failure handled by ordinary control flow;
10. default group failure cancels siblings deterministically;
11. supervisor child failure leaves siblings running but every outcome is
    collected;
12. dropped started task handle rejected;
13. bounded spawn backpressure;
14. `try_spawn` returns unstarted owned work on resource failure;
15. unbounded recursive async rejected under `@no_alloc` without storage proof;
16. blocking foreign call documents delayed cancellation;
17. no application dependency smuggled through ambient task state;
18. compare signature/boilerplate against Go `context.Context`, Swift tasks, and
    Kotlin coroutine scopes.

## Current recommendation

The direct-style async reset becomes cleaner with one additional principle:

> **Task-control state follows the structured task tree; application authority
> follows ordinary Kero values.**

Cancellation therefore does not pollute every function signature, but neither
does it become a hidden exception. Async cleanup can suspend where its lexical
scope permits it, without making every destructor or resource type asynchronous.