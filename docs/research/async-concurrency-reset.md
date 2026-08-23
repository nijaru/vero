# Async and concurrency reset

Status: active vNext design candidate. This document supersedes the old
“calling an async function creates a cold affine `Task`” proposal when the two
conflict.

## Decision summary

Kero should separate **suspension** from **concurrency** more strongly than the
old proposal.

1. `async fn` means the function may suspend.
2. `await f()` calls `f` as part of the **current task**; it does not create a
   child task or first-class future value.
3. Concurrency is introduced only by explicit structured spawn operations.
4. Prefer `spawn let` to `async let` because `spawn` names the semantic action.
5. `Task[T, E]` is a handle/state for explicitly spawned concurrent work, not
   the return value of every async call.
6. Safe spawned work is structured: a child cannot outlive its owning scope or
   explicitly owned supervisor.
7. Started frames may be address-stable internally, but Kero does not expose
   Rust-style `Pin`; general non-relocatability is a type capability.
8. `Drop` never suspends. Async cleanup is explicit control flow or a
   structured-scope epilogue.
9. Same-task statically known async calls must be compatible with `@no_alloc`.
10. Dynamic/erased async execution must make frame storage/allocation explicit.

## Why reset the old model

The old Kero proposal had a useful property: task creation was visible and
tasks were affine. But making **every async call** first produce a cold `Task`
conflates two concepts:

- “this call may suspend my current computation”; and
- “create an independently scheduled concurrent computation”.

Rust's `async fn -> Future` model demonstrates the costs of making the first
concept a first-class future value by default. Futures become compiler-generated
state-machine types, self-referential states lead to `Pin`, async traits and
dynamic dispatch become difficult because the returned future has an opaque
size, and deeply nested future types/frame layouts create memory-layout and
compile-time pressure.

C++ coroutines show another danger: coroutine state is normally dynamically
allocated unless the compiler can prove a nested-storage optimization, and
reference parameters can become dangling if the frame outlives their owners.

Swift's structured-concurrency model provides the better semantic split for
Kero: all async functions execute within a task, an async call remains sequential
inside that task, and explicit child-task constructs create concurrency.

Kero can take that semantic split without inheriting Swift's ARC/runtime cost
model.

## Direct async calls

```text
async fn fetch(url: Str) -> Result[Response, NetError]:
    ...

async fn load(url: Str) -> Result[Document, LoadError]:
    let response = await fetch(url)?
    parse(response)
```

`await fetch(url)` means:

1. begin/call `fetch` as part of the current task;
2. run until it returns or reaches a suspension point;
3. if it suspends, make the current task resumable and yield to its executor;
4. later resume the same logical task;
5. continue the caller when `fetch` returns.

There is no intermediate source-level `Future[Response]` or cold `Task` value.
The call is sequential in exactly the sense a synchronous function call is
sequential, except that the task may yield execution at `await` points.

An async function may call synchronous code without `await`. Calling an async
function requires `await` at the source point where suspension can propagate.

## Explicit concurrency

### Fixed child set: `spawn let`

Working syntax:

```text
spawn let users = fetch_users()
spawn let orders = fetch_orders()

let u = await users?
let o = await orders?
combine(u, o)
```

`spawn let`:

- creates one child task immediately;
- binds an affine child handle/result state;
- associates the child with the current lexical structured scope;
- transfers/captures values according to the task's execution domain;
- makes allocation/effect cost visible in compiler metadata;
- never means “just call this async function later”.

The exact spelling can still change, but **spawn must be semantically visible**.

### Dynamic child set: task groups

A task group owns a dynamically sized set of children. The group is lexical and
nonescaping/dependent on its scope. Only the owner adds children, preserving a
single deterministic creation order.

Conceptually:

```text
async with TaskGroup[WorkError]() as group:
    for item in items:
        group.spawn(owned item) fn(cancel):
            await process(cancel, item)

    await group.join()?
```

Surface details are open; the invariants are not.

## Child completion and errors

A child cannot become a hidden error channel.

For `spawn let`, normal scope exit requires the result to have been explicitly
observed/consumed according to the handle contract. On abnormal parent exit,
the structured scope requests child cancellation and joins children before
releasing parent storage they may depend on.

For task groups, a visible `join`/result iteration is the ordinary success/error
observation point. If several children independently fail, the group uses a
documented deterministic arbitration rule such as lowest creation index for the
primary causal error; cancellation-observation errors from siblings do not
replace that cause.

A trap is different: a terminal trap/abort may skip teardown entirely.

## Cancellation

Cancellation is cooperative.

Kero never asynchronously destroys another task's stack or bypasses
initialization/destruction invariants. Cancellation requests become observable
only at explicit cancellation-aware operations or checks.

A useful design is to keep cancellation as an ordinary typed value at APIs that
need to observe it:

```text
async fn copy(cancel: Cancellation, source: Source, sink: Sink)
    -> Result[(), CopyError]:
    while true:
        cancel.check()?
        let chunk = await source.read(cancel)?
        ...
```

The executor/task runtime owns the linkage between parent and child tokens, but
there is no type-directed ambient provider lookup. Libraries may choose not to
observe cancellation in a short atomic step.

Cancellation-aware APIs document whether cancellation leaves inputs untouched,
returns transferred ownership, or may have completed a visible prefix.
Cancellation may never silently lose an affine resource.

## Frame model

### Same-task frames

The compiler owns the representation of direct async continuation frames.
Source types do not include a nested future type for every call.

For a statically known direct async call, the compiler should be able to use:

- caller-owned continuation storage;
- a statically sized nested frame slot;
- frame-slot reuse across mutually exclusive awaits;
- stack/segmented-stack storage where the runtime profile supports it;
- scalarization/elimination when suspension is proven impossible on a path.

The semantic contract is that **an ordinary direct async call does not imply an
owning heap allocation**.

`@no_alloc` checks the chosen semantic path and rejects any async operation whose
required frame/runtime storage cannot be supplied without allocation.

### Avoid recursive future-type growth

Because async calls do not return source-level future state-machine types, an
outer async function's source type does not recursively embed every callee's
future type. Frame layout remains a compiler/runtime implementation problem with
explicit metadata, rather than a generic type-system phenomenon.

KIR should represent suspension states and frame requirements separately from
ordinary result types.

### Explicitly spawned frames

A spawned child has a lifetime that can overlap its parent continuation, so it
needs independent frame ownership. The runtime may allocate this frame by
default; this is an allocation effect.

A future systems profile can provide:

- caller-provided task storage;
- fixed-capacity task groups;
- arena/task-slab providers;
- statically allocated embedded executor task slots.

Those are explicit storage strategies, not source changes to async function
semantics.

## Non-relocatable async/runtime state

Once a frame contains self-references or has been registered with a runtime,
its physical location may need to remain stable.

Kero handles this through the general `Relocatable` capability model. A started
frame/runtime object may be non-relocatable without wrapping it in `Pin[T]` or
changing every protocol receiver signature.

Result-place initialization constructs such frames directly in final storage.
This is a language-wide mechanism shared with intrusive kernel structures, DMA,
and in-place objects—not an async-only exception.

## Async callable abstraction

Do not make a `Future` protocol the universal async ABI.

A statically known `async fn` has an ordinary async callable signature and is
called directly. A generic higher-order API that accepts an async callback can
use a checked compiler-known async callable capability/protocol whose
suspension/result contract is part of its signature.

If a callback must be type-erased, the erased form is explicit and must state
its frame-storage strategy. Possible future concepts:

```text
DynAsyncRef[Input, Output, Error]
DynAsyncBox[Input, Output, Error]
```

A borrowed erased async callable can use caller-provided/runtime frame storage;
an owning erased async callback may allocate. Neither conversion is implicit.

## Structured scopes and cleanup

Synchronous `Drop` cannot await. Therefore structured child teardown is not a
normal destructor call.

An async structured scope has a compiler-defined epilogue:

1. determine the parent exit reason;
2. request cancellation of unfinished children when required;
3. asynchronously join those children;
4. preserve the parent's original error/None/cancellation unless the normal
   explicit join was the operation discovering a child error;
5. run ordinary synchronous `defer`/destruction after children no longer depend
   on captured parent storage.

This epilogue is visible in KIR/effect metadata even if it is concise in source.
A trap makes no epilogue guarantee.

## Long-lived concurrency without unsafe detach

Servers and runtimes need work that lives longer than a lexical request scope.
Do not solve that by making `detach()` the everyday escape hatch.

Instead provide an explicitly owned long-lived scope, conceptually:

```text
let services = Supervisor.new(...)
services.spawn(...)
...
await services.shutdown()?
```

A `Supervisor`/`ServiceGroup` owns its children and has an explicit shutdown
protocol. The program/root runtime owns the supervisor. Child lifetime is still
owned and inspectable; it is simply longer than one lexical function scope.

A truly abandoned OS/runtime task, if ever needed, belongs behind a narrow
runtime/unsafe boundary where ownership of captures and process-lifetime storage
is explicit.

## Executor domains and transfer

Same-task `await` does not imply cross-thread movement and therefore does not
require captured/local values to be `Send`.

`spawn let` has two possible designs:

- executor-local spawn, which can retain non-`Send` values; and
- transferable spawn, which may run on another worker and requires owned
  captures to be `Send` and shared captures to refer to `Sync` values.

Do not make legality depend on an executor's accidental current implementation.
The spawn operation/API declares its domain. A general `TaskGroup.spawn` that
may use a worker pool requires the transfer capabilities; an explicitly local
scope can be less restrictive.

## Shared mutation

Keep shared mutation as a library abstraction over a small unsafe primitive.

### Mutex

A normal `Mutex[T]` exposes scoped exclusive access. The lock guard/view cannot
escape and ordinary mutex-held code cannot suspend.

A callback/accessor form is attractive because the compiler can guarantee the
exclusive projection ends before suspension:

```text
mutex.with_lock(fn(mut value):
    update(value)
)
```

The acquisition itself may block; blocking and suspension are separate effects.
An `AsyncMutex` is a distinct later abstraction with explicit fairness and
cancellation semantics.

### Interior mutability

Safe shared mutation primitives ultimately require a compiler-known unsafe
interior-mutability cell. Do not make arbitrary fields mutable through shared
references. `Cell`, atomics, locks, and concurrency containers build audited
safe interfaces over this primitive.

## Atomics

Keep explicit standard memory orders:

- `Relaxed`
- `Acquire`
- `Release`
- `AcqRel`
- `SeqCst`

There is no default order. Invalid load/store/failure-order combinations are
compile errors.

Atomic RMW integer arithmetic uses modulo/wrapping semantics as part of the
atomic operation; ordinary trapping integer arithmetic is not silently applied
between interleavings.

The memory model should use standard happens-before terminology and be validated
with architecture litmus tests on x86-64 and AArch64. Safe code cannot create a
data race without violating an unsafe alias/`Send`/`Sync` contract.

Volatile access is not synchronization.

## Channels and ownership

A channel send transfers ownership of `T`. Ordinary channels require `T: Send`
for cross-worker execution.

Dependent references tied to local storage cannot be smuggled through a channel
unless their source lifetime/transfer domain proves they remain valid. The safe
default is that channels carry owned/independently valid values, not local
borrows.

Channel queue allocation and capacity are explicit in effect metadata. Systems
profiles can provide bounded/fixed-storage channels for `@no_alloc` paths.

## Parallelism is separate

`async`/`await` expresses suspension and task concurrency. It is not the general
SIMD/CPU-parallel programming model.

Bulk parallel operations should live in explicit libraries/schedules that can
state partitioning, reduction, determinism, allocation, and hardware placement.
This aligns with Kero's algorithm / placement / schedule separation for
heterogeneous compute.

## Rejected directions

### Cold `Task` from every async call

Rejected as the default because it makes suspension look like task creation and
pushes future/frame representation into ordinary type semantics.

### Rust-style `Pin` as the public answer

Rejected. Stable-address requirements are a property of types/places and
result-place construction, not an async wrapper that infects receiver APIs.

### Implicit child tasks

Rejected. `await f()` is sequential. Concurrency is spelled with `spawn` or a
structured concurrency object.

### Safe arbitrary detach

Rejected. It destroys the lifetime tree that makes borrowed captures,
cancellation, and shutdown statically understandable.

### Async destructors

Rejected for the core cleanup model. Suspending teardown is structured control
flow.

### Actor-only language model

Rejected as core. Actor/service abstractions are useful libraries/runtime
patterns, but making every object/thread relationship actor-specific would
limit kernels, numeric code, embedded work, and synchronous applications.

## Acceptance tests

Before stabilizing the reset, require:

1. nested same-task async calls with no owning allocation;
2. `@no_alloc` async call chain;
3. direct async recursion policy with explicit bounded/unbounded frame behavior;
4. two `spawn let` children borrowing safe parent read-only data;
5. executor-local spawned work containing a non-`Send` resource;
6. worker-pool spawn rejecting the same resource;
7. task-group deterministic error arbitration;
8. cancellation during ownership-transferring I/O without resource loss;
9. abnormal parent exit cancelling/joining children before parent destruction;
10. mutex callback rejecting suspension;
11. bounded fixed-storage channel in a no-allocation profile;
12. long-lived supervisor with deterministic shutdown;
13. erased async callback where allocation/storage cost is source-visible;
14. x86-64/AArch64 atomic litmus suite;
15. comparison with equivalent Rust and Swift code on frame size, allocation,
    source ownership annotations, diagnostics, and runtime.
