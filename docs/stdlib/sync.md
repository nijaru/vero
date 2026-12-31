# Concurrency and time

[Standard library](README.md) · [`std.sync`](#stdsync) · [Task admission](#task-admission) · [`std.time`](#stdtime) · [Bounded channels](#bounded-channels)

## `std.sync`

### Shared ownership

`Shared[T]` uses a worker-local reference count. `Shared[T]` and
`Weak[T]` are affine and neither `Send` nor `Share`.

```vero
fn Shared.new(take value: T) -> Shared[T] ! AllocationError
fn Shared.new_recover(take value: T) -> Shared[T] ! (AllocationError, T)
fn share(self) -> Shared[T]
fn downgrade(self) -> Weak[T]
accessor always inspect(self) -> read T
```

`Weak[T]` provides

```vero
fn share(self) -> Weak[T]
fn upgrade(self) -> Shared[T]?
```

`Arc[T]` uses an atomic reference count. `Arc[T]` and `ArcWeak[T]` are
affine and implement both `Send` and `Share` when `T: Send + Share`.

```vero
fn Arc.new(take value: T) -> Arc[T] ! AllocationError
fn Arc.new_recover(take value: T) -> Arc[T] ! (AllocationError, T)
fn share(self) -> Arc[T]
fn downgrade(self) -> ArcWeak[T]
accessor always inspect(self) -> read T
```

`ArcWeak[T]` provides

```vero
fn share(self) -> ArcWeak[T]
fn upgrade(self) -> Arc[T]?
```

For both families, `new` drops the input on refusal and returns
`AllocationError`. `new_recover` returns the input with the error. `share` retains a handle
of the same kind and `downgrade` creates a weak handle and retains
the receiver's strong ownership. The last strong drop destroys the
payload. `upgrade` returns a new strong handle if the payload is still
alive, or `None` otherwise. An `ArcWeak` upgrade and the last strong drop
are ordered atomically. Any derived read depends on a live strong handle.
Use `with value = handle.inspect() { ... }` to read the payload.
A strong handle always has a payload, but never grants mutable access
to it. The operation that can miss is `weak.upgrade()`.

### Mutexes

`Mutex[T]` is non-poisoning and implements `Send` and `Share` when
`T: Send`.

```vero
fn Mutex.new(take value: T) -> Mutex[T] ! AllocationError
fn Mutex.new_recover(take value: T) -> Mutex[T] ! (AllocationError, T)
fn lock(self) -> MutexGuard[T] from self
fn try_lock(self) -> MutexGuard[T]? from self
```

On refusal, `Mutex.new` drops the input. `Mutex.new_recover` returns it
with the error for retry.

`MutexGuard[T]` is affine, worker-confined, and dependent on its mutex.
It provides

```vero
accessor always access(mut self) -> mut T
accessor always inspect(self) -> read T
fn unlock(take self) -> void
```

A successful lock always gives access to the protected value.
Use `with mut value = guard.access() { ... }` to change it or
`with value = guard.inspect() { ... }` to read it. Leaving the block
ends the projection, **not** the lock. To release the lock before using a
snapshot, put the guard itself in the block that produces the snapshot:

```vero,run
import std.sync.Mutex

fn main() {
    let count = Mutex.new(41)?
    let saved = {
        let guard = count.lock()
        with n = guard.inspect() {
            n
        }
    }
    let Some(next) = count.try_lock() else {
        trap()
    }
    assert(saved == 41)
    (take next).unlock()
}
```

`unlock` consumes the guard and releases the lock. Implicit `Drop` also
releases it. A guard cannot be released until all derived accesses end.
`lock` is non-cancellable. On contention it parks the waiting fiber, or
blocks the waiting OS thread in a freestanding thread profile.
`try_lock` is non-blocking and returns `None` if the lock is unavailable.
Both forms of release publish prior writes to the next successful
`lock` or `try_lock`, including a waiting caller. See
[host visibility](../spec/08-concurrency-and-compute.md#host-visibility).

The guard pins only its holder to the worker. A contending fiber parks
without blocking that worker, so the scheduler can run the holder even
when both use the same worker. Release wakes parked waiters under the
scheduler's fairness policy. Keep guards out of cancellation-aware waits.

### Atomics

`Atomic[T]` implements `Send` and `Share` for `bool`, `i8`, `i16`,
`i32`, `i64`, `u8`, `u16`, `u32`, `u64`, `int`, `uint`, `Ptr[U]`,
and `MutPtr[U]`. The ordering type here is `std.sync.Ordering`.

```vero
pub enum Ordering { Relaxed, Acquire, Release, AcqRel, SeqCst }

fn Atomic.new(value: T) -> Atomic[T]
fn load(self, order: Ordering = .SeqCst) -> T
fn store(self, value: T, order: Ordering = .SeqCst) -> void
fn swap(self, value: T, order: Ordering = .SeqCst) -> T
fn compare_exchange(self, expected: T, desired: T,
    success: Ordering = .SeqCst, failure: Ordering = .SeqCst) -> T ! T
fn fetch_add(self, value: T, order: Ordering = .SeqCst) -> T
fn fetch_sub(self, value: T, order: Ordering = .SeqCst) -> T
```

`swap` returns the previous value. `compare_exchange` stores `desired`
and returns the previous value when it equals `expected`. On mismatch
it returns the observed value as an error and leaves the atomic unchanged.
It has no spurious failure. The fetch operations are integer-only. They
return the previous value and wrap the result modulo `2^width` in
two's-complement representation, using the target width for `int` and
`uint`.

`.Relaxed` guarantees atomicity and per-location modification order
without publishing writes to other locations. `.Release`, `.AcqRel`, and
`.SeqCst` writes publish preceding effects to an acquire read (`.Acquire`,
`.AcqRel`, or `.SeqCst` on a read or read-modify-write, or `.Acquire` or
`.SeqCst` failure ordering on a failing `compare_exchange`) that observes
the write or an unbroken chain of atomic read-modify-writes from it; any
plain atomic `store` breaks that chain, and reading an equal value from an
unrelated write does not publish. `.SeqCst` additionally participates in a
single total order across all `.SeqCst` operations. See
[host visibility](../spec/08-concurrency-and-compute.md#host-visibility).
Loads accept `.Relaxed`, `.Acquire`,
and `.SeqCst`. Stores accept `.Relaxed`, `.Release`, and `.SeqCst`.
Read-modify-write operations accept all five orderings on success.
For `compare_exchange`, failure accepts `.Relaxed` for any success
ordering, `.Acquire` with `.Acquire`, `.AcqRel`, or `.SeqCst` success,
and `.SeqCst` only with `.SeqCst` success. The compiler rejects constant
invalid orderings. An invalid runtime ordering traps before the operation.

## Task admission

`std.sync.available_parallelism() -> int` returns an estimate of the host's
available hardware parallelism (always at least `1`) without allocating or
suspending. On Linux it counts CPUs in the calling thread's affinity mask
and returns `1` if the query fails. It does not account for cgroup CPU
quotas or report the scheduler's worker count.

`s.spawn` takes a task and, optionally, an input to return on refusal.
Both forms take positional arguments. The last argument is a single-use
closure returning `R`, bound to the shared registrar `s`.

| Call | On admission | On refusal |
| --- | --- | --- |
| `s.spawn(\|\| work())` | `Ok(handle)` | `Err(reason)` |
| `s.spawn(take input, \|item\| work(take item))` | `Ok(handle)` | `Err((reason, input))` |

The handle has type `TaskHandle[R] from s` and `reason` is a `SpawnError`.
Preparation acquires the task's captures. Admission holds the prepared capture loans through the scope drain,
and tasks borrowing `s` may spawn descendant tasks onto `s` as long as admission
remains open, including during a normal drain. Cancellation closes
admission. The same drain waits for every admitted descendant.
`SpawnError` reports scheduling refusal, including cancellation before
admission. On refusal the callable never runs, its prepared owned captures
are destroyed, and prepared loans are released.

An explicit input must have type `T: Send + Storable`. The result is `Result[TaskHandle[R], (SpawnError, T)]`.
Successful admission guarantees one entry into the task body even if
cancellation arrives before scheduling. The task owns the input. On refusal the error owns that same
input; other captures follow the ordinary `spawn` rules. Pass a tuple if
several owners must come back together. `spawn` never retries.
See [task preparation and cleanup](../spec/08-concurrency-and-compute.md#structured-concurrency).

A task can return a worker-local result. Dropping the handle
leaves destruction to the producing worker before drain completes.
`join` requires `R: Send` because delivery can cross workers.

Both admission results are `@must_use`. A successful `TaskHandle[void]` can be
discarded without a binding once admission has been handled. Non-`void`
handles are `@must_use`. Inside `s`, the affine `TaskHandle[R] from s`
exposes `join(take self) -> R`. It may suspend until the end of task cleanup and delivers
the result once. The delivered result's dependencies stay protected
through its last use. Drain destroys an unobserved result before
`s` exits.

The task sees writes made before its captures were handed to the
scheduler. Join publishes that task's writes through cleanup, even on
typed failure. Only drain covers all descendants and abandoned results.
See [host visibility](../spec/08-concurrency-and-compute.md#host-visibility).

Hosted `Scope` is `Share` for `spawn`, `cancel(self) -> void`, and
`is_cancelled(self) -> bool`, including when borrowed by tasks spawned in it.
`scope s(deadline: instant)`
accepts a monotonic `std.time.Instant`, obtained from `Instant.now()`
and [duration arithmetic](#stdtime). Nested scopes inherit
cancellation and any earlier deadline. The body and admitted tasks
observe the scope's cancellation in cancellation-aware waits, including
through ordinary helper calls. Cancellation wakes those waits and
leaves scope exit responsible for draining admitted tasks and I/O.
An early transfer out of the scope requests cancellation before cleanup
and drain. Normal body completion drains without requesting cancellation.
Use `scope.cleanup(deadline: instant) { ... }` to run cleanup under
a fresh cancellation context bounded by its own `Instant`, including
from a `defer` in an already-cancelled scope.
See [structured concurrency](../spec/08-concurrency-and-compute.md#structured-concurrency).

## Cooperative progress

`std.sync.checkpoint() -> void ! Cancelled` gives other tasks an opportunity
to run and reports cancellation of the current context, including an expired
deadline. If it suspends, it checks for cancellation on resumption. Success
doesn't prevent a later cancellation. Outside a cancellation context it
succeeds. It needs no timer or task admission.

Put a checkpoint between bounded pieces of work in a traversal, not inside
a pure predicate. For example, this scan can stop even when no byte matches:

```vero,run
import std.sync.{Cancelled, checkpoint}

fn contains(data: [u8], target: u8) -> bool ! Cancelled {
    var start = 0
    for start < data.len() {
        checkpoint()?
        let end = if data.len() - start > 4096 { start + 4096 } else { data.len() }
        for byte in data[start..end] {
            if byte == target { return true }
        }
        start = end
    }
    return false
}

fn main() -> ! Cancelled {
    assert(contains(b"hello", b'e')?)
}
```

A single call need not switch tasks. See the
[hosted progress rule](../spec/08-concurrency-and-compute.md#suspension-and-worker-affinity).

## `std.time`

```vero
fn Duration.ns(n: u64) -> Duration
fn Duration.us(n: u64) -> Duration
fn Duration.ms(n: u64) -> Duration
fn Duration.secs(n: u64) -> Duration
fn Duration.as_ns(self) -> u64
fn Duration.as_ms(self) -> u64
fn Duration.as_us(self) -> u64
fn Duration.as_secs(self) -> u64

fn SystemTime.now() -> SystemTime
fn SystemTime.unix_secs(self) -> i64
fn SystemTime.unix_nanos(self) -> i64

fn Instant.now() -> Instant
fn Instant.after(self, duration: Duration) -> Instant
fn Instant.elapsed(self) -> Duration
fn Instant.duration_since(self, earlier: Instant) -> Duration

fn sleep(d: Duration) -> void ! Cancelled
fn sleep_until(deadline: Instant) -> void ! Cancelled
```

`Duration` represents a nonnegative whole number of nanoseconds up to
`u64.max`. Constructors convert their named units and saturate on
overflow. `as_us`, `as_ms` and `as_secs` truncate to whole microseconds,
milliseconds and seconds, respectively. `Duration` and
`Instant` implement `Equal` and `Order` by magnitude and by monotonic
clock reading, respectively. `Instant.now` reads the hosted monotonic
clock. `after` saturates at the greatest instant. `duration_since`
saturates at zero for a later `earlier` argument and at the greatest
duration on overflow. `elapsed` is `Instant.now().duration_since(self)`.

`SystemTime.now()` samples the hosted wall clock. `unix_nanos` returns
signed nanoseconds relative to 1970-01-01 00:00:00 UTC, saturated to the
`i64` range. `unix_secs` rounds this reading down to whole seconds. The
wall clock may jump backwards; use `Instant` for deadlines and elapsed time.

`sleep` waits until `Instant.now().after(d)` using one initial clock
reading. `sleep_until` waits for an absolute monotonic deadline. Both
are hosted `may_suspend` operations that park the current fiber and
preserve its worker pin. An already-cancelled context fails immediately.
Otherwise a reached deadline succeeds, including one already reached
on entry. Cancellation that wins before timer completion returns
`Err(Cancelled)`. `Cancelled` is the same standard unit error exported
by `std.sync` and `std.time` and implements `Debug`.

## Bounded channels

`std.sync.Channel.[T].bounded(capacity: int) -> (Sender[T], Receiver[T]) ! ChannelError`
reserves an empty FIFO with fixed positive capacity. Creation can fail
on invalid capacity or allocation refusal. Channels accept storage-eligible
owned `T` without scoped view dependencies. With `T: Send`, both endpoints
are `Send + Share`. Senders can be cloned. The receiver has one owner;
multiple workers can borrow it to take distinct items from the same queue.

```vero
enum SendError[T] { Closed(T), Cancelled(T) }
enum TrySendError[T] { Closed(T), Full(T) }
enum RecvError { Cancelled }
enum TryRecvError { Closed, Empty }

fn Sender.send(self, take item: T) -> void ! SendError[T]
fn Sender.try_send(self, take item: T) -> void ! TrySendError[T]
fn Sender.clone(self) -> Sender[T]
fn Sender.close(take self) -> void
fn Receiver.recv(self) -> T? ! RecvError
fn Receiver.try_recv(self) -> T ! TryRecvError
fn Receiver.close(self) -> void
```

Workers need no lock around `recv`. Each item goes to one worker, not
to all of them. FIFO orders removal, not processing or completion.
Which worker gets the next item is unspecified.

```vero,run
import std.sync.{Atomic, Channel}

fn main() -> ! SpawnError {
    let (tx, jobs) = Channel.[int].bounded(2) catch _ => trap()
    let total = Atomic.[int].new(0)
    scope pool {
        for _ in 0..3 {
            pool.spawn(|| {
                for let Some(n) = jobs.recv() catch _ => break {
                    total.fetch_add(n);
                }
            })?;
        }
        for n in 1..11 {
            tx.send(n) catch _ => trap()
        }
        (take tx).close()
    }
    assert(total.load() == 55)
}
```

Close or drop the last sender **before** normal scope drain. Otherwise
workers waiting on an empty queue can keep the scope from finishing.
Any borrower can call `Receiver.close` to stop new sends for everyone.
Cancelling a pending receive affects only that wait, not the channel.

A full queue parks `send`. An empty, open queue parks `recv`.
`try_send` and `try_recv` are non-suspending: `try_send` immediately
commits to a free slot or returns `.Full(item)` or `.Closed(item)` with
the original owner; `try_recv` immediately returns an item or fails with
`.Empty` (open and empty) or `.Closed` (closed and drained).
Cancellation interrupts waits, not immediately ready operations. Even in a
cancelled scope, a send can fill a free slot and a receive can take a
queued item. A closed sender path returns the item, and a closed,
drained receiver returns `None`. Both waits are `may_suspend` and preserve
worker pinning.
Each send has one commit point when the queue or receiver accepts
ownership. If close or cancellation wins before commit, return
`.Closed(item)` or `.Cancelled(item)` with the actual unaccepted
owner. Once committed, the send succeeds and later cancellation cannot
reclaim the item. A receive completes by taking an item as `Some(item)`
or observing a closed and drained queue as `None`. Cancellation that
wins before completion fails with `.Cancelled` and leaves queued items
available.

`Sender.clone` explicitly retains an independent sender handle in
constant time without allocating a queue. Consuming `Sender.close` or
dropping a sender releases that handle immediately. The queue closes
for receive when the last sender closes or drops, so a receiver drains
buffered items in FIFO order before seeing `None`. `Receiver.close`
idempotently shuts down the queue from the consumer side and still
allows draining. Dropping the receiver shuts down the queue and destroys
remaining buffered owners once. Queue closure prevents new sends from
committing and wakes waiters. Handle counting and closure synchronize
with concurrent operations. Cloning, closing, and endpoint cleanup
are non-suspending.

Receiving an item makes writes preceding its send visible. A successful
send does not confirm processing, even if the sender waited for space.
If the receiver never called `close`, `None` makes writes preceding each
sender's close or drop visible. After receiver close, rely only on the
individual items for publication, not on `None`. Join or drain to observe
later producer cleanup. See
[host visibility](../spec/08-concurrency-and-compute.md#host-visibility).
