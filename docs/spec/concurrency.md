# Concurrency

## Scope

This document specifies the eventual Kero concurrency surface. It is not a
general-program v0 prerequisite: the first usable milestone is single-threaded
and may defer all suspension, task, channel, and parallel-execution runtime
work until a real workload requires it. Every construct in this document is a
later-profile proposal unless a future profile specification promotes it;
prototype references below to “v0” mean the first concurrency design, not the
general-program-v0 language profile.

Kero separates suspension, concurrency, parallel execution, and host-thread
blocking.

- `async` means a function may suspend and must be awaited.
- a task is concurrent work scheduled by an executor.
- parallel execution is an executor decision, not a promise made by `async`.
- `blocking` means a callable may synchronously occupy the execution thread that
  invokes it in a way that can delay unrelated executor progress.

These properties are independent. An async caller may suspend while work runs
in another execution domain without itself being `blocking`.

## Async values and runtime boundary

Calling an `async` function creates a cold affine `Task[T, E]`: it has not
started work merely because it was constructed. `await` drives that task on the
current executor. `async let` and `TaskGroup.spawn` are the proposed profile's
forms that start ordinary concurrent children immediately.

```text
let report = build_report()        # cold Task[Report, ReportError]
let ready = await report?          # starts and awaits it here

async let users = fetch_users()    # starts one scoped child now
```

A `Task` is affine. A cold task may be explicitly discarded with
`consume(task)`, which consumes it without starting work. A started task must be
awaited or remain owned by a structured concurrency primitive until that
primitive joins it. Dropping an unfinished task is a compile error; there is no
safe detached-task escape hatch.

A task is `Send` only when its frame and captures are `Send`; it is never
implicitly `Sync`. Before it starts, a cold task may move like any other affine
value. Once `await`, `async let`, or a structured primitive starts it, the
runtime owns an address-stable frame until completion. Frame pinning is a
compiler/runtime contract and is not exposed as a general user-visible `Pin`
type.

`consume(task)` is rejected for a started task because cancellation and joining
may suspend; use `await` or let its structured owner perform the cancellation
epilogue instead.

The proposed concurrency runtime supplies the current executor, timers, I/O
integration, and the checked boundary used for blocking offload. User-defined
executors and scheduler selection are not language semantics.

`await` and `async let` remain in the current executor domain. Their task frames
need not be `Send` unless a later operation explicitly transfers them.
`TaskGroup.spawn`, by contrast, creates work that the runtime may move to
another worker thread. Its capture and result rules therefore enforce transfer
requirements independently of one executor implementation.

## Task groups

`TaskGroup[T, E]` is the proposed profile's only dynamic multi-child nursery.
`T` is the successful child result type and `E` is the group error type. The
resultless case is `TaskGroup[(), E]`; it is not a second concurrency primitive.
Together with single-child `async let`, task groups cover safe child creation.
Every child completes before its lexical scope exits; the proposal has no
unscoped safe `spawn`.

The nursery scope uses a dedicated statement:
`async with TaskGroup[T, E]() as group:`. The expression must construct a
`TaskGroup[T, E]`; `group` is an affine binding owned by the lexical scope. The
`async` prefix is semantic, not decorative: cancellation and joining on an
error path may suspend. This is not a general async context-manager protocol.

`spawn` accepts a non-escaping compiler-supplied
`AsyncCallableOnce[(), T, E]`, starts the cold task immediately, and takes
ownership of its closure environment until the child completes. A task-group
child must be non-blocking. `TaskGroup.spawn` never treats a parent `blocking`
annotation as permission to run a blocking child on an ordinary executor
worker; blocking work crosses the explicit offload boundary described below.

Both `T` and `E` must be `Send`: successful values and non-cancellation errors
may move from a worker back into group-owned storage. A result that contains
dependent views also remains subject to Kero's dependency/provenance rules: its
anchors must remain live, satisfy the required cross-thread sharing contract,
and remain representable after transfer to the parent. An initial concurrency
implementation may conservatively require dependency-free child results until
the generalized dependent-values model is implemented; it must not erase
provenance or silently copy a view to make a result transferable.

`AsyncCallableOnce[Input, Output, E]` is a compiler-supplied callable family;
source cannot implement it by declaring an ordinary protocol. Conceptually its
call operation is
`fn call_once(self: owned, cancel: Cancellation, input: Input) -> Task[Output, E]`.
The group passes the child cancellation token as an ordinary explicit argument.
Other dependencies are ordinary parameters or captures and satisfy the same
ownership and `Send`/`Sync` rules as any other task-frame input.

`spawn` may allocate child storage through the runtime allocator and aborts on
exhaustion like other ordinary allocating operations. `try_spawn(work)` is the
recoverable form; allocation failure returns the unstarted owned callable in
`TrySpawnError[F]`, so retry or synchronous fallback remains possible. Neither
form is allowed in `@no_alloc` code in the proposed concurrency profile.

### Result ownership and completion

A successful child transfers its `T` into the group. The group owns that value
until the parent explicitly collects it. Completion timing never changes
ownership.

The proposed resultful completion operation is:

```text
TaskGroup[T, E].collect(self: mut) async -> List[T]!E
```

The resultless specialization additionally provides:

```text
TaskGroup[(), E].join(self: mut) async -> ()!E
```

Both forms wait until every started child has completed or finished its
cooperative cancellation path, then close the group. Subsequent `spawn`,
`collect`, or `join` calls are compile errors when statically visible and
runtime contract violations otherwise.

`collect()` transfers all successful child results to the parent in **creation
order**, not completion order. Each `spawn` receives a monotonically increasing
creation index from the lexical owner of the group, so the collection order is
independent of scheduler completion order. Each `T` is moved exactly once; the
operation never implicitly clones a result. Its allocation behavior remains
visible in the callable effect summary, and an implementation may transfer or
reuse group-owned result storage when that preserves the `List[T]` contract.

A resultful `TaskGroup[T, E]` where `T != ()` has no result-discarding `join()`.
If a workload does not need child values, its child callable should return `()`
and use `TaskGroup[(), E]`. This keeps ownership intent visible and avoids
buffering or destroying values that the API declared as meaningful results. An
intentional discard after collection uses Kero's ordinary explicit discard
mechanism (`let _ = ...`) rather than a task-specific must-use exception.

The first concurrency profile does not add completion-order iteration or a
`next()` API. Workloads that need a producer/consumer stream, incremental
backpressure, or partial-result delivery should use channels. A later
completion-order API may be added only with explicit nondeterminism, failure,
and cancellation semantics.

### Errors and deterministic teardown

The group error type is explicit. When a child returns a non-cancellation error,
the group records that failure and requests cooperative cancellation of its
siblings. Errors produced only by observing that cancellation request are
teardown outcomes and never replace a non-cancellation failure.

If more than one child ultimately returns a non-cancellation error, the group
selects the one with the lowest creation index among those returned errors.
This gives a deterministic arbitration rule for a fixed set of observed
failures. It does **not** claim that the set itself is schedule-independent:
cooperative cancellation can cause one execution to observe a domain failure
that another execution turns into cancellation before that failure occurs.
Kero must not describe inherently cancellation-sensitive concurrent failure as
globally deterministic.

Applications that require deterministic per-child error identity or aggregation
should make domain failure part of the successful child result—for example,
return an owning `Result[U, DomainError]` as `T`—and reserve group-level `E` for
failures that should cancel the nursery. `collect()` then orders those child
results by creation index and the parent can apply an explicitly deterministic
aggregation policy.

The runtime retains cancellation provenance separately from the child's
converted `E`; `From[Cancelled]` does not erase the distinction used to classify
teardown cancellation versus a non-cancellation error.

On group failure, `collect()` and resultless `join()` wait for all children to
settle, drop any successful results still owned by the group in reverse creation
order, and return the selected `Err(E)`. `collect()` never returns a partial
`List[T]` together with an error. If an application wants streaming partial
results, it should use a channel.

If the enclosing scope exits through an existing error, `None` propagation, or
cancellation before `collect`/`join`, the runtime cancels and joins every child,
drops retained child results, and preserves the original exit result. A normal
scope exit with unfinished children is a compile error.

This implicit abnormal-exit join is a structured async scope epilogue, not a
`defer` or `Drop` action. Scope exit first requests cancellation and
asynchronously joins child tasks, then releases group-owned child results, then
runs ordinary synchronous cleanup and destruction for the enclosing scope.
Children therefore finish before any captured parent value is dropped. If the
process traps, no teardown phase is guaranteed.

```text
fn process_parallel(items: Span[Str]) async -> ()!ProcessError {
    async with TaskGroup[(), ProcessError]() as group {
        for index in 0..items.len {
            group.spawn(fn[borrow items, copy index](_cancel: Cancellation) async -> ()!ProcessError {
                process(items[index])?
                Ok(())
            })
        }
        await group.join()?
    }
    Ok(())
}

fn load_all(paths: Span[Str]) async -> List[Document]!LoadError {
    async with TaskGroup[Document, LoadError]() as group {
        for index in 0..paths.len {
            group.spawn(fn[borrow paths, copy index](_cancel: Cancellation) async -> Document!LoadError {
                load_document(paths[index])
            })
        }
        let documents = await group.collect()?
    }
    Ok(documents)
}
```

`TaskGroup` is neither `Send` nor `Sync` and may not be captured by a child.
Only its lexical owner creates children. This keeps creation order,
cancellation, and the completion boundary explicit rather than turning a group
into a general shared task registry.

### Scoped captures

A task-group closure may capture:

- an immutable borrow of `T: Sync` for the group lifetime;
- an `owned` value of `T: Send`, transferring it into the child;
- a `copy` value whose type is `Copy` and satisfies transfer requirements.

It may not capture a mutable borrow, a value with non-thread-safe interior
mutation, or a borrow that the child can store, return, or send beyond the
structured group lifetime. The parent cannot use an immutable capture in a
conflicting way until the group closes.

Structured concurrency does not extend an ordinary lexical borrow bound. In
particular, a child started inside a loop may not borrow an iteration-local
binding past the end of that iteration merely because the task group itself
lives longer. A per-iteration value may be copied or moved into the child when
its type permits that. Otherwise the child should borrow a stable outer source
and capture a `Copy` index/key, as in the examples above. This preserves the
ordinary closure rule that each iteration binding is fresh without inventing a
hidden lifetime extension for tasks.

Dependencies used by a child are ordinary closure captures or callable
parameters. A borrowed dependency captured by `TaskGroup.spawn` must be named
and be `Sync`; an owned dependency transferred into a child must be named and
be `Send`. The group passes `Cancellation` as an explicit child-call argument;
there is no `using`/`with` provider lookup. An executor-local `async let` needs
only the ordinary local borrow rules.

`Send` means an owned value can move to another executor. `Sync` means a
shared borrow may be used concurrently. Safe structural types receive these
conformances by compiler derivation even though the protocols are marked
`unsafe`; a user-written or non-derivable conformance must use
`unsafe implement Protocol for Type` and records the invariant as an API
obligation. Raw pointers and foreign
handles are neither by default.

```text
unsafe protocol Send
unsafe protocol Sync
```

The borrow itself does not require `Send` because it remains inside the group
lifetime, but its referent must be `Sync` because the child may run on another
thread. Kero does not make the legality of a capture depend on whether one
runtime happens to schedule that child locally. Executor-local non-`Send` work
uses ordinary `await` or `async let`, not `TaskGroup.spawn`.

## Blocking effects and offload

`blocking` is a callable property meaning that direct execution may
synchronously occupy the current execution thread long enough to impede an
async executor. It is distinct from suspension.

An ordinary async callable that directly invokes a `blocking` operation is
itself `blocking` unless the call occurs across a compiler-known execution-domain
boundary. `async let` is executor-local, so starting a blocking async child with
`async let` does not erase that property. The enclosing callable remains
`blocking`.

`TaskGroup.spawn` is stricter: ordinary task-group children must be non-blocking
regardless of whether the parent is marked `blocking`, because the standard task
group may schedule them on executor workers whose progress must not be stalled.
A blocking child must instead cross an explicit blocking-offload runtime/provider
boundary.

The concurrency profile must provide such a boundary; the exact public spelling
is still provisional. Conceptually:

```text
let result = await offload_blocking(work)?
```

Its checked contract is:

- `work` is a synchronous `blocking` callable;
- the runtime never executes started work on the caller's ordinary async
  executor thread;
- arguments/captures and returned values satisfy the required `Send`/`Sync`
  transfer rules;
- the call is structured: it does not return while started work still owns
  borrowed parent storage or affine inputs whose lifetime depends on the call;
- admission is bounded; saturation suspends or uses an explicit recoverable
  admission result rather than spawning unbounded threads;
- allocation/admission effects are part of the provider contract;
- waiting for correctly offloaded work is a suspension effect on the caller,
  **not** a `blocking` effect;
- once synchronous work has started, cancellation never force-kills its thread
  or skips cleanup.

If cancellation is requested before queued work starts, the runtime may remove
the work from the queue and dispose of or return its owned inputs according to
the offload API's declared cancellation contract. Once work starts, a
non-cooperative blocking callable runs to completion; the awaiting parent remains
suspended until that work returns and ownership can be reconciled safely. A
blocking callable that accepts an explicit `Cancellation` value may return early
cooperatively.

The offload facility is for bounded blocking calls that eventually finish.
Long-lived blocking loops, dedicated device threads, and persistent foreign
workers require a separate managed service/thread lifecycle with explicit
shutdown and join semantics; they must not consume the bounded offload pool
indefinitely.

## Scoped synchronization

Shared mutation uses ordinary library synchronization types, not a second
language ownership rule. The standard `Mutex[T]` exposes a scoped operation:

Its API signature is `Mutex[T].with_lock[R, E, F](self, work: F) blocking -> R!E`
with the constraint `where F: CallableOnce[mut T, R!E]` (shown schematically
with the body omitted).

`work` receives the only mutable view of `T`; the view and lock cannot escape
the call. Its effect summary must be non-suspending, so a lock can never be
held across `await`. `Mutex[T]` is `Sync` only when `T` is `Send`. This provides
the common shared-state escape hatch without creating accidental async lock
lifetimes. Acquiring a `Mutex` may block the calling thread, so latency-critical
async code must use a non-blocking design, an explicit blocking offload where
appropriate, or a later `AsyncMutex`; that type is deferred until a real
cancellation, fairness, and lock-order contract is specified.

In this proposal, `CallableOnce` is the ordinary synchronous, nonblocking
callback family and carries no implicit provider lookup. Therefore the callback
itself cannot call a `blocking` operation, even though `with_lock` may block
while acquiring the mutex and consequently has a `blocking` effect on its
caller. This is the proposed critical-section rule; a separate `noblocking:`
lexical assertion is not needed for this API.

### Atomics and memory order

The standard library provides `AtomicBool`, fixed-width unsigned and signed
atomics, and platform-width `AtomicInt`/`AtomicUInt` on targets that support
them. Every load, store, read-modify-write, and fence names its `MemoryOrder`:
`Relaxed`, `Acquire`, `Release`, `AcqRel`, or `SeqCst`. There is no default
ordering.

```text
if READY.load(order: Acquire) {
    consume(DATA.load(order: Relaxed))
}

READY.store(true, order: Release)
```

The type checker rejects invalid combinations, such as `Release` on a load or
failure ordering stronger than the successful ordering of compare-exchange.
Atomic operations are non-suspending but may be used inside async code;
`Atomic` is not a substitute for compound invariants that require `Mutex`.
Volatile device or MMIO access is separate unsafe raw-pointer functionality and
is never implied by atomics.

Kero's atomic memory model uses the standard happens-before relations implied
by relaxed, acquire/release, and sequentially consistent operations. Safe code
is data-race-free by construction. Conflicting non-atomic accesses without a
happens-before relation are undefined behavior and can arise only after an
unsafe aliasing or `Send`/`Sync` promise is violated; the optimizer may assume
they do not occur.

Atomic integer read-modify-write arithmetic wraps modulo the type width. It
does not use ordinary Kero's trapping `+` semantics because another thread can
change the operand between a check and the atomic update. Algorithms needing a
checked invariant use compare-exchange and handle overflow explicitly.
`SeqCst` operations participate in one global order consistent with
happens-before; `Relaxed` guarantees atomicity but no inter-thread ordering.

`Mutex.with_lock` always unlocks on ordinary success, `Err`, `None`
propagation, or cancellation observed inside its non-suspending callback. Kero
does not need mutex poisoning because traps abort rather than unwind through
shared state. A recoverable callback error does not imply that protected data is
invalid; protocols needing rollback encode it explicitly.

The callback is checked as if enclosed by `nosuspend:`. A `nosuspend:` block
rejects `await`, `async let`, `async with`, and calls whose public effect may
suspend. It does not by itself reject a `blocking` call; host-thread blocking
and task suspension remain separate properties. A callable contract that also
requires non-blocking execution checks that property independently.

## Cancellation

Cancellation is cooperative. Safe Kero never asynchronously kills a stack or
skips destructors. Every running task owns a cancellation token. An async
function that observes cancellation receives `cancel: Cancellation` as an
ordinary explicit parameter.

Starting a cold task installs the token for that execution: ordinary `await`
receives the token passed by its caller, `async let` receives an explicitly
created linked child token, and `TaskGroup.spawn` creates a token linked to both
the parent and group and passes it to the child callable. A caller may pass a
narrower linked token with the same lifetime and transfer guarantees.
Cancellation-aware operations and `cancel.check()` return a typed `Cancelled`
error that callers may convert with `From`.

```text
fn copy_stream(cancel: Cancellation) async -> ()!CopyError {
    # CopyError implements From[Cancelled].
    while true {
        let next = await source.read()?
        match next {
            None => break
            Some(chunk) => sink.write(chunk)?
        }
        cancel.check()?
    }
    Ok(())
}
```

On parent error, cancellation, or group failure, the runtime requests
cancellation and waits for all structured children. A non-cooperative foreign
or blocking call can delay scope exit; safe Kero offers no force-kill escape
hatch. Such work must cross a provider/runtime boundary whose cancellation and
shutdown behavior is explicit.

A cancellation request does not silently widen `TaskGroup[T, E]` or an async
function's declared error type. It is a signal. A child that observes it via
`cancel.check()` or a cancellation-aware operation returns `Cancelled`, which
must fit its declared `E` directly or through `From[Cancelled]`; a child that
does not observe it may finish normally. The enclosing operation likewise
propagates cancellation only at an explicit observation point. This keeps
cancellation cooperative, typed, and visible rather than introducing a hidden
second error channel.

Every cancellation-aware library operation documents a cancellation-safety
contract: whether cancellation leaves its input untouched, returns uncommitted
ownership, or may have completed a visible prefix of work. Operations may not
silently lose an affine value when they observe cancellation. Stateful
operations that cannot offer a useful cancellation point finish their current
atomic step before returning instead of pretending to be cancellable.

## Tasks and `async let`

`async let` starts one scoped child and binds a `Task[T, E]`. It does not
silently await at first ordinary use; the source must use `await`.

```text
fn build_report() async -> Report!ReportError {
    async let users = fetch_users()
    async let orders = fetch_orders()
    Ok(combine(await users?, await orders?))
}
```

Every `async let` task must be awaited exactly once on every normal path. It may
not be discarded with `consume`. If a scope exits by error, `None` propagation,
or cancellation first, its unfinished children receive cooperative cancellation
and are joined during the structured async epilogue while the original exit
result is preserved. A normal scope exit with an unawaited `async let` is a
compile error, so child failures never become hidden errors.

Because `async let` stays in the current executor domain, a child callable that
may block the executor propagates `blocking` to the enclosing callable. Use the
checked blocking-offload boundary when the intent is to suspend the parent while
synchronous work executes elsewhere.

## Channels

Channels transfer ownership between concurrent domains. `Channel[T].new()`
creates an MPSC `Sender[T]` and a single `Receiver[T]`; `T` must implement
`Send`. Sending moves the value. A channel never carries borrows, storage tied
to a narrower allocator scope, or a mutable alias.

Channel construction allocates its queue through the runtime allocator.
`Channel.new` aborts on exhaustion; `Channel.try_new` returns
`(Sender[T], Receiver[T])!AllocError`. A later custom-allocation profile must
state any additional endpoint provenance explicitly.

```text
fn producer(owned tx: Sender[String]) async -> ()!ChannelError {
    await tx.send(String.new("hello"))?
    Ok(())
}

fn consumer(owned rx: Receiver[String]) async -> ()!ChannelError {
    while true {
        match await rx.recv()? {
            None => break
            Some(message) => print(message)
        }
    }
    Ok(())
}

fn main() async -> ()!ChannelError {
    let (tx, rx) = Channel[String].new()
    async with TaskGroup[(), ChannelError]() as group {
        group.spawn(fn[owned tx](_cancel: Cancellation) async -> ()!ChannelError {
            await producer(consume(tx))
        })
        group.spawn(fn[owned rx](_cancel: Cancellation) async -> ()!ChannelError {
            await consumer(consume(rx))
        })
        await group.join()?
    }
    Ok(())
}
```

`send(owned value: T)` is async. It waits for capacity and returns
`()!SendError[T]`; a closed receiver returns the unsent value inside
`SendError`, so ownership is never lost. `try_send(owned value: T)` is the
non-suspending form and returns `()!TrySendError[T]`, whose `Full(value)` and
`Closed(value)` cases likewise return ownership. `recv()` is async and yields
`(T?)!RecvError`; a closed, drained channel yields `None`. Capacity, including
a zero-capacity rendezvous channel, is an explicit constructor option. No
channel operation silently blocks an executor thread.

`Sender[T].clone()` explicitly creates another producer handle; sender handles
are `Send` and `Sync` when `T: Send`. The channel becomes sender-closed when the
last `Sender` is dropped, after which `recv` drains queued values and yields
`None`. A sender cannot globally close handles it does not own.
`Receiver.close()` is the explicit consumer-side shutdown: it rejects future
sends, wakes blocked senders with their values, and still permits draining
already committed values. Dropping the receiver has the same rejection effect
without a drain opportunity.

Cancellation before a send commits returns the unsent value. After a send
commits, the receiver owns the value and the send completes successfully;
cancellation cannot report failure after ownership has transferred. A cancelled
receive leaves the next queued value in the channel. These commit points are
part of the channel API contract, not scheduler timing accidents.

## CPU data parallelism and accelerators

Task groups are for irregular concurrent work. They are not Kero's eventual
SIMD or bulk-parallel syntax. A later standard library may add deterministic
parallel maps, reductions, and chunked iteration with explicit scheduling and
reduction laws. The compiler may auto-vectorize an ordinary loop, but programs
must not rely on that for correctness or performance contracts.

GPU kernels are a separate future execution domain with distinct address
spaces, synchronization, and buffer-transfer rules. Host task groups do not
run inside kernels.

## Deferred

Actors, supervision trees, detached tasks, distributed tasks, automatic
parallelization, completion-order task-group iteration, `select`, MPMC channels,
and the final public spelling/configuration surface for blocking offload remain
deferred.

The semantic distinction between blocking the current executor thread and
suspending while work runs in a blocking-capable domain is not deferred: later
runtime APIs must preserve it. Blocking offload must have bounded admission,
structured ownership, cancellation, and shutdown semantics. Long-lived blocking
services need a separate managed lifecycle rather than an unbounded or
indefinitely occupied offload pool.

Channels are deliberately MPSC with one receiver in the proposed concurrency
profile. There is no implicit `select` or MPMC endpoint: `select` needs a
deterministic winner, cancellation commit points, and a starvation/fairness
contract, while MPMC needs explicit receiver ownership and wake-up semantics. A
future channel design may add these only after a workload corpus demonstrates
that the contracts reduce more complexity than explicit task coordination.
