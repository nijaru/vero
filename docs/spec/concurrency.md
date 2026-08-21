# Concurrency

## Scope

This document specifies the eventual Kero concurrency surface. It is not a
general-program v0 prerequisite: the first usable milestone is single-threaded
and may defer all suspension, task, channel, and parallel-execution runtime
work until a real workload requires it. Every construct in this document is a
later-profile proposal unless a future profile specification promotes it;
prototype references below to “v0” mean the first concurrency design, not the
general-program-v0 language profile.

Kero separates suspension, concurrency, and parallel execution.

- `async` means a function may suspend and must be awaited.
- a task is concurrent work scheduled by an executor.
- parallel execution is an executor decision, not a promise made by `async`.

This prevents a common performance mistake: I/O concurrency and multi-core
data parallelism are related, but they are not the same abstraction.

## Async values and runtime boundary

Calling an `async` function creates a cold affine `Task[T, E]`: it has not
started work merely because it was constructed. `await` drives that task on the
current executor. `async let` and `TaskGroup.spawn` are the proposed profile's
only forms that start a concurrent child immediately. This makes sequential suspension and
concurrent execution distinguishable in source.

```text
let report = build_report()        # cold Task[Report, ReportError]
let ready = await report?          # starts and awaits it here

async let users = fetch_users()    # starts one scoped child now
```

A `Task` is affine. A cold task may be explicitly discarded with
`consume(task)`, which consumes it without starting work. A started task must be
awaited; `async let` tasks must be awaited exactly once, and a `TaskGroup` owns
its children until `await group.join()?`. Dropping an unfinished task is a
compile error; there is no safe detached-task escape hatch. A task is `Send`
only when its frame and captures are `Send`; it is never implicitly `Sync`.
Before it starts, a cold task may move like any other affine value. Once
`await`, `async let`, or a structured primitive starts it, the runtime owns an
address-stable frame until completion. Frame pinning is a compiler/runtime
contract and is not exposed as a general user-visible `Pin` type.

`consume(task)` is rejected for a started task because cancellation and joining
may suspend; use `await` or let its structured owner perform the cancellation
epilogue instead.

The proposed concurrency runtime supplies the current executor, timers, and I/O
integration, but user-defined executors and scheduler selection are not
language semantics.
`await` and `async let` remain in the current executor domain. Their task frames
need not be `Send` unless a later operation explicitly transfers them.
`TaskGroup.spawn`, by contrast, creates work that the runtime may move to
another worker thread. Its capture rules therefore enforce the transfer
requirements independently of the chosen executor implementation.

## Task groups

`TaskGroup[E]` is the proposed profile's only multi-child nursery. Together
with single-child `async let`, it covers safe child creation. Every child
completes before its lexical scope exits; the proposal has no unscoped safe
`spawn`.

The nursery scope uses a dedicated statement:
`async with TaskGroup[E]() as group:`. The expression must construct a
`TaskGroup[E]`; `group` is an affine binding owned by the lexical scope. The
`async` prefix is semantic, not decorative: cancellation and joining on an
error path may suspend. Normal exit still requires the visible
`await group.join()?`.
This is not a general async context-manager protocol.

The join operation is an ordinary suspending callable with signature
`TaskGroup[E].join(self: mut) async -> ()!E` (shown schematically with its body
omitted), so its task and error propagation remain visible.

Joining closes the group after all started children have completed; the
structured scope still performs the cancellation/join epilogue on abnormal
exit.

```text
fn process_parallel(items: Span[Str]) async -> ()!ProcessError:
    async with TaskGroup[ProcessError]() as group:
        for item in items:
            group.spawn(fn[borrow item](_cancel: Cancellation) async -> ()!ProcessError:
                process(item)?
                Ok(())
            )
        await group.join()?
    Ok(())
```

`spawn` accepts a non-escaping compiler-supplied
`AsyncCallableOnce[(), (), E]`, starts the cold task immediately, and takes
ownership of its closure environment until join. It does not accept a
synchronous callable or infer whether a returned value should become concurrent
work. CPU-parallel synchronous work belongs to the separate bulk-parallel
layer. A child marked `blocking` is permitted only when the enclosing callable
also declares `blocking`; otherwise the checker rejects the spawn because the
child could hide a host-thread block behind the task boundary. The enclosing
`blocking` effect is the conservative contract even when the runtime schedules
the child on another worker.

`AsyncCallableOnce[Input, Output, E]` is a compiler-supplied callable family;
source cannot implement it by declaring an ordinary protocol. Conceptually its
call operation is `fn call_once(self: owned, cancel: Cancellation, input: Input)
-> Task[Output, E]`. The group passes the child token as an ordinary explicit
argument. Other dependencies are ordinary parameters or captures and satisfy
the same ownership and `Send`/`Sync` rules as any other task-frame input.

`spawn` may allocate child storage through the runtime allocator and aborts on
exhaustion like other ordinary allocating operations. `try_spawn(work)` is the
recoverable form; allocation failure returns the unstarted owned callable in
`TrySpawnError[F]`, so retry or synchronous fallback remains possible. Neither
form is allowed in `@no_alloc` code in the proposed concurrency profile.

The group error type is explicit. Every child task must produce `()!E` for the
group's `E`. If any child returns a non-cancellation error, the group retains
that causal error and requests cooperative cancellation of its siblings.
Errors produced by observing that cancellation request are teardown outcomes;
they never replace the retained causal error. `await group.join()?` is required
on every normal path after a child has been started; it waits for teardown and
returns the retained error. If several children independently return
non-cancellation errors before observing the request, `join` selects the one
with the lowest creation index. Each `spawn` receives that monotonically
increasing index from the lexical owner of the group, so arbitration stays
deterministic inside loops. The runtime preserves cancellation provenance
separately from the child's converted `E`; `From[Cancelled]` does not erase the
distinction used for group arbitration.

If the enclosing scope exits through an existing error, `None` propagation, or
cancellation before `join`, the runtime cancels and joins every child as cleanup
and preserves that original exit result. A normal scope exit with unfinished
children is a compile error. This makes the only normal child-error propagation
site the visible `await group.join()?`, rather than an implicit error at block exit.
`join` closes the group; subsequent `spawn` or `join` calls are compile errors.

This implicit error-path join is a structured async scope epilogue, not a
`defer` or `Drop` action. Scope exit first requests cancellation
and asynchronously joins child tasks, then runs ordinary synchronous cleanup
and destruction for the enclosing scope. Children therefore finish before any
captured parent value is dropped. If the process traps, no teardown
phase is guaranteed.

`TaskGroup` is neither `Send` nor `Sync` and may not be captured by a child.
Only its lexical owner creates children. This keeps creation order,
cancellation, and the join boundary explicit rather than turning a group into a
general shared task registry.

### Scoped captures

A task-group closure may capture:

- an immutable borrow of `T: Sync` for the group lifetime;
- an `owned` value of `T: Send`, transferring it into the child;
- `Copy` values.

It may not capture a mutable borrow, a value with non-thread-safe interior
mutation, or a borrow that the child can store, return, or send. The parent
cannot use an immutable capture in a conflicting way until the group joins.

Dependencies used by a child are ordinary closure captures or callable
parameters. A borrowed dependency captured by `TaskGroup.spawn` must be named
and be `Sync`; an owned dependency transferred into a child must be named and
be `Send`. The group passes `Cancellation` as an explicit child-call argument;
there is no `using`/`with` provider lookup. An executor-local `async let` needs
only the ordinary local borrow rules.

`Send` means an owned value can move to another executor. `Sync` means a
shared borrow may be used concurrently. Safe structural types receive these
conformances by compiler derivation even though the protocols are marked
`unsafe`; a user-written or non-derivable conformance must use `unsafe extend`
and records the invariant as an API obligation. Raw pointers and foreign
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

### Scoped synchronization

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
async code must use a non-blocking design or a later `AsyncMutex`; that type is
deferred until a real cancellation, fairness, and lock-order contract is
specified.

In this proposal, `CallableOnce` is the ordinary synchronous, nonblocking
callback family and carries no implicit provider lookup. Therefore the callback itself cannot
call a `blocking` operation, even though `with_lock` may block while acquiring
the mutex and consequently has a `blocking` effect on its caller. This is the proposed critical-section rule; a separate `noblocking:` lexical
assertion is not
needed for this API. If a future synchronization primitive accepts an
arbitrary suite rather than an effect-safe callable, that design must revisit
the local assertion before it is admitted.

### Atomics and memory order

The standard library provides `AtomicBool`, fixed-width unsigned and signed
atomics, and platform-width `AtomicInt`/`AtomicUInt` on targets that support
them. Every load, store, read-modify-write, and fence names its `MemoryOrder`:
`Relaxed`, `Acquire`, `Release`, `AcqRel`, or `SeqCst`. There is no default
ordering.

```text
if READY.load(order: Acquire):
    consume(DATA.load(order: Relaxed))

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
suspend. It does not reject a `blocking` call; host-thread blocking and task
suspension remain separate effects.

## Cancellation

Cancellation is cooperative. Safe Kero never asynchronously kills a stack or
skips destructors. Every running task owns a cancellation token. An async function that observes
cancellation receives `cancel: Cancellation` as an ordinary explicit parameter.

Starting a cold task installs the token for that execution: ordinary `await`
receives the token passed by its caller, `async let` receives an explicitly
created linked child token, and `TaskGroup.spawn` creates a token linked to both
the parent and group and passes it to the child callable. A caller may pass a
narrower linked token with the same lifetime and transfer guarantees. Cancellation-aware operations and
`cancel.check()` return a typed `Cancelled` error that callers may convert with
`From`.

```text
fn copy_stream(cancel: Cancellation) async -> ()!CopyError:
    # CopyError implements From[Cancelled].
    while true:
        let next = await source.read()?
        match next:
            None => break
            Some(chunk) => sink.write(chunk)?
        cancel.check()?
    Ok(())
```

On parent error, cancellation, or group failure, the runtime requests
cancellation and waits for all children. A non-cooperative foreign call can
delay group exit; safe Kero offers no force-kill escape hatch. Such calls must
be isolated behind an explicit foreign/runtime boundary.

A cancellation request does not silently widen `TaskGroup[E]` or an async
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
fn build_report() async -> Report!ReportError:
    async let users = fetch_users()
    async let orders = fetch_orders()
    Ok(combine(await users?, await orders?))
```

Every `async let` task must be awaited exactly once on every normal path. It may
not be discarded with `consume`. If a
scope exits by error, `None` propagation, or cancellation first, its unfinished
children receive cooperative cancellation and are joined during the structured
async epilogue while
the original exit result is preserved. A normal scope exit with an unawaited
`async let` is a compile error, so child failures never become hidden errors.
An `async let` child marked `blocking` likewise requires the enclosing callable
to declare `blocking`; starting a child is not an effect-erasing escape hatch.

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
fn producer(owned tx: Sender[String]) async -> ()!ChannelError:
    await tx.send(String.new("hello"))?
    Ok(())

fn consumer(owned rx: Receiver[String]) async -> ()!ChannelError:
    while true:
        match await rx.recv()?:
            None => break
            Some(message) => print(message)
    Ok(())

fn main() async -> ()!ChannelError:
    let (tx, rx) = Channel[String].new()
    async with TaskGroup[ChannelError]() as group:
        group.spawn(fn[owned tx](_cancel: Cancellation) async -> ()!ChannelError:
            await producer(consume(tx))
        )
        group.spawn(fn[owned rx](_cancel: Cancellation) async -> ()!ChannelError:
            await consumer(consume(rx))
        )
        await group.join()?
    Ok(())
```

`send(owned value: T)` is async. It waits for capacity and returns
`()!SendError[T]`; a
closed receiver returns the unsent value inside `SendError`, so ownership is
never lost. `try_send(owned value: T)` is the non-suspending form and returns
`()!TrySendError[T]`, whose `Full(value)` and `Closed(value)` cases likewise
return ownership. `recv()` is async and yields `(T?)!RecvError`; a closed, drained
channel yields `None`. Capacity, including a zero-capacity rendezvous channel,
is an explicit constructor option. No channel operation silently blocks an
executor thread.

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
parallelization, and a general blocking offload pool (`spawn_blocking` /
`block_in_place`) are deferred. The `blocking` effect remains caller-visible
and propagates through task boundaries; the proposal does not pretend that a
task group
isolates host-thread blocking from an executor. Offload admission needs a
runtime capacity, shutdown, cancellation, and ownership contract.

Channels are deliberately MPSC with one receiver in the proposed concurrency
profile. There is no implicit
`select` or MPMC endpoint: `select` needs a deterministic winner, cancellation
commit points, and a starvation/fairness contract, while MPMC needs explicit
receiver ownership and wake-up semantics. A future channel design may add
these only after a workload corpus demonstrates that the contracts reduce more
complexity than explicit task coordination.
