# 8. Concurrency and Compute

## Thread safety and synchronization

`Send` permits ownership and destruction to cross a thread boundary.
`Share` permits concurrent shared reads across threads. The checker
derives both structurally through fields, variants, and callable captures.
Generic code uses declared bounds. Cross-thread exclusive access requires
`Send` for the accessed value and a disjoint loan. Cross-thread shared
access requires `Share`. An opaque or erased interface publishes the
markers its callers can rely on.
`Send` and `Share` govern where existing values may be used. They
confer no authority to construct an aggregate or access its private
fields.

See [standard library concurrency markers](../stdlib/collections.md#concurrency-markers)
for guarantees on owners and channel endpoints.

- `Shared[T]` and `Weak[T]` are worker-local with neither `Send` nor
  `Share`. Even an owned handle cannot transfer to another worker.
- `Arc[T]` owns shared storage with an atomic reference count. It and
  its weak counterpart `ArcWeak[T]` are affine and implement `Send` and
  `Share` when `T` implements both. `Arc.inspect` yields a shared read
  place dependent on the strong handle. See the
  [shared ownership API](../stdlib/sync.md#shared-ownership).
- `Mutex[T]` is `Send` and `Share` when `T: Send`. A lock grants
  exclusive access through a dependent, thread-confined guard. Release
  ends that access. Contention parks the waiter and leaves the worker
  free to schedule the holder. The guard pins its holder through
  release. See the [mutex API](../stdlib/sync.md#mutexes).
- `Atomic[T]` is `Send` and `Share` for supported scalar and pointer types.
  Its default operations are sequentially consistent. Weaker ordering
  uses an explicit `std.sync.Ordering` argument. See the [atomic API](../stdlib/sync.md#atomics).

<a id="structured-concurrency-scope-and-spawn"></a>

## Structured concurrency

`scope s { ... }` registers work with a lexical scope.
`s.spawn(task) -> TaskHandle[R] ! SpawnError from s` accepts a
[registrar-bound task callable](06-callables-and-erasure.md#registrar-bound-task-callables)
returning `R`. It can run at most once. The checker proves that borrowed
storage survives the drain of this particular `s`. Owned captures and
values accessed exclusively across workers require `Send`. Shared
captures require `Share`. Exclusive loans must be disjoint from
concurrent access, including access by the
parent. Checked splits of `view mut [T]` and disjoint named struct
`region`s can establish disjointness.

```vero
fn bump_pair(mut xs: [u32]) -> void ! SpawnError {
    var (left, right) = mut xs.split_at(1)
    scope s {
        s.spawn(|| { left[0] = left[0].wrapping_add(1) })?
        s.spawn(|| { right[0] = right[0].wrapping_add(1) })?;
    }
}
```

For two or more elements, each task can update its half even when both
loans are active. Argument preparation follows ordinary acquisition
order, including acquiring owned captures by moving affine values into
the prepared environment. Successful admission guarantees exactly one entry into the task body,
even if cancellation wins before its first instruction. The registrar takes that environment
and protects its captures before any task code executes. Admitted capture
loans are held through the drain of `s`, including task cleanup.
`SpawnError` reports admission refusal. On refusal no task code runs,
the prepared environment's initialized owned captures are dropped, and
prepared capture loans are released. Moves already completed during
preparation remain completed.

`s.spawn(take input, |item| body)` acquires the input before the
closure's captures. Its result is `Result[TaskHandle[R], (SpawnError, T)]`
with the same handle dependency on `s`. The input must be
`T: Send + Storable`: it can cross workers and survive independently of
the registrar. Use ordinary captures for loans protected by the drain.

- On admission, the task owns `item` even if it never reads it.
  Cancellation after admission does not return the input.
- On refusal, protect the original input for the error, destroy the
  other owned captures in reverse preparation order and release this
  attempt's loans. The caller gets `Err((.Refused, input))`. The
  closure does not survive. A retry prepares a new closure.
- Neither refusal nor retry releases loans from earlier admissions.
  Refusal can mean cancellation. It does not promise that another
  attempt will succeed or that running the work locally is appropriate.

On every ordinary exit from a scope, save any outgoing payload.
An early transfer (`fail`, propagating `?`, `return`, `break`, or
`continue`) requests cancellation of every scope it exits before
running crossed lexical cleanup. Normal body completion drains without
requesting cancellation. In both cases, run scope-local cleanup with
task loans still protected and drain all admitted tasks and their
outstanding I/O. Anything a task borrows must survive that drain.
Outer cleanup and reuse follow it. In `return scope s { 42 }`, the scope
finishes normally before the return. In `scope s { return 42 }`, the
return crosses the scope and requests cancellation before its defers run.

`TaskHandle[R] from s` is affine and confined to its registrar's lifetime.
The spawn result is `@must_use`. After handling admission, a caller may
discard a `TaskHandle[void]` directly and let the scope drain the task.
At the end of a block write `s.spawn(|| work())?;` or
`let _ = s.spawn(|| work())?`. Without the semicolon or binding, the
handle is the block's value. A semicolon **after** the scope is too late:
the handle would already have crossed its drain.
Handles with non-`void` result types are `@must_use`.
Inside `s`, `join(take self) -> R` consumes the handle, waits through task
cleanup, and delivers the result exactly once. Delivery to a different
thread requires `R: Send`. Any backing dependency carried by `R` must
survive delivery and remains protected through its last use, even past
the drain if ordinary dependency checking permits the result to leave
`s`. A result cannot borrow storage destroyed by the task's cleanup.
Dropping a handle abandons observation. Drain destroys any unobserved
result with its dependencies protected before `s` exits. A result
that is worker-confined must be delivered or destroyed on its owning
worker.

### Host visibility

On the host, when one operation publishes to another, effects before the
first happen before code following the second. This ordering combines
transitively with program order. It applies whether the operation waits
or completes immediately. It neither grants access nor shortens a loan.

- On successful admission, effects before making the prepared captures
  available to the scheduler happen before task entry. The task need not
  wait for the spawning call to return.
- The joined task's effects through task-local cleanup happen before
  `join` delivers its result, including a typed failure. Joining a parent
  does not join its descendants or release the registrar's loans.
- Drain publishes all admitted work, including descendants, scoped I/O,
  task cleanup and destruction of abandoned results, to the continuation
  after drain. Cleanup that runs before drain cannot rely on this ordering.
- Releasing a mutex publishes to the next successful acquisition of that
  mutex, including direct handoff. A failed `try_lock` gives no such guarantee.
- Sending an item publishes effects preceding the send to the receive
  that delivers that item. Reusing a freed slot gives the sender no
  guarantee of seeing receiver writes. Use a reply to confirm processing.
- If the receiver has never called `close`, each sender handle's release
  publishes to the receive that observes a closed, empty channel. After
  receiver close, that observation gives no sender-wide guarantee.
  Neither form of closure waits for work after a sender's release.
- Every `Atomic[T]` location has a single modification order covering its
  writes. A write with `.Release`, `.AcqRel`, or `.SeqCst` (a `store` or
  a writing read-modify-write) publishes preceding effects to an acquire
  read of that same atomic (a `load`, a read-modify-write with `.Acquire`,
  `.AcqRel`, or `.SeqCst`, or a failing `compare_exchange` with `.Acquire`
  or `.SeqCst` failure ordering) when that read observes either that write
  or a later write in an unbroken chain of atomic read-modify-writes
  starting from it. Any plain atomic `store` breaks that chain.
  Publication depends on observing a write in that chain, not merely
  reading an equal value written elsewhere. `.Relaxed` orders only that
  location's modification order and does not publish other effects.
  `.SeqCst` operations additionally participate in a single total order
  consistent with each location's modification order and happens-before.

Cancellation, timeout, scheduling, refused admission and dropping a task
handle do not by themselves publish unrelated data.

Normal fallthrough includes producing the value of the scope expression.
A transfer that stays inside it does not request cancellation. Returning
that value *after* the scope completes differs from returning from inside
it: the latter crosses the scope boundary and requests cancellation.

### Cooperative cancellation and deadlines

Hosted `Scope` is `Share` and provides `spawn` with or without an input,
`cancel(self) -> void` (an idempotent request), and
`is_cancelled(self) -> bool` (a query). A task spawned in `s` can borrow
`s` to query or trigger cancellation, or to spawn descendant tasks onto `s`
whose captures survive `s`'s drain. Admission stays open until cancellation
or drain completion; every admitted descendant is awaited by the same drain
before `s` exits. A scope ordinarily inherits its parent's cancellation and
effective deadline.
`scope s(deadline: instant) { ... }` evaluates
the deadline once before entering and uses the earlier of that monotonic
instant and any inherited deadline. Use `Instant.now().after(Duration.ms(n))`
with [`std.time`](../stdlib/sync.md#stdtime) for a relative timeout. The addition
saturates at the maximum representable instant. Reaching the effective deadline
requests cancellation for that scope and its descendants. Cancellation
of a child leaves its parent and siblings active.

Tasks observe cancellation at explicit queries and cancellation-aware
waits. A request wakes parked cancellation-aware waits with an explicit
cancellation outcome if the operation can still be interrupted. Each API
defines its completion race and any effects that survive. For example,
a hosted task can cancel a [queued file read](../stdlib/io.md#blocking-io),
but once a worker claims the read, scope exit waits for it to return.
A running task keeps its normal control flow and cleanup obligations.
Cancellation closes the registrar to new admissions through `SpawnError`.
Admission that wins the race with cancellation still runs and must drain.
Neither cancellation nor a deadline shortens the completion wait in
`join` or scope drain.

`scope.cleanup(deadline: instant) { ... }` evaluates a required
`Instant` once, then runs the block and its lexical cleanup in a fresh
cancellation context with that deadline. It inherits neither
cancellation nor an earlier deadline from the enclosing context.
Nested scopes inside the block inherit the cleanup context normally.
This form can run in `defer` to give cancellation-aware shutdown work
its own time budget. Expiry cancels its waits under the usual cooperative
rules. On exit the enclosing cancellation context resumes.

Bounded [channels](../stdlib/sync.md#bounded-channels) support backpressure
and cancellation-aware send and receive. Channels carry storage-eligible
owned `T` without scoped view dependencies, with `T: Send` across workers.
Cancellation applies only when the operation would wait. An immediately
ready operation, including a closed-channel result, completes normally
even when cancellation was already requested.
A send transfers its item exactly once at acceptance by the queue or
receiver. If closure or cancellation wins first, `SendError[T]` returns
the actual unaccepted item in `.Closed(T)` or `.Cancelled(T)`.
Shared borrows of the same receiver can wait concurrently. Each item goes
to exactly one successful receive, in FIFO order of removal. This does
not order the tasks' returns or their subsequent work. No task is
guaranteed a particular item or share of the work.
`recv(self) -> T? ! RecvError` returns `None` when closed and drained
and fails with `.Cancelled` if cancellation wins. Cancelling one wait
does not close the channel or cancel other waits. Close wakes all waiters
and leaves buffered items available to receive. Parking preserves worker
affinity.

### Suspension and worker affinity

Hosted scopes run on a work-stealing M:N scheduler with stackful fibers.
Network I/O can park the current fiber until the socket is ready, using
`kqueue` on macOS and `epoll` on Linux. Ordinary calls can suspend without
`async` or `await` annotations.

With a bounded set of cooperative tasks and available workers for their
affinities, repeated [checkpoints](../stdlib/sync.md#cooperative-progress)
and participating waits give runnable peers opportunities to run, even
if the waits are always ready. These include channel send and receive,
mutex lock, sleep, task join, scope drain and nonempty socket transfers
as well as connect and accept. A scheduling opportunity doesn't turn a
committed result into cancellation. Nonblocking probes, cancellation
queries and ordinary CPU loops don't provide this guarantee. There is no
execution order, equal share or response-time bound.

Module interfaces export a checked `may_suspend` fact. This effect
covers transitive calls, scope drains, implicit destruction, and
deferred cleanup. Opening a device, initializing buffers, submitting work,
starting a download, waiting and releasing device resources can all block
in the driver. Constructing launch descriptors and inspecting buffer lengths
or forming spans do not enter the driver.

`may_suspend` covers all valid arguments. For a direct call, the checker
also uses `conditional_effects` to distinguish possible parking and blocking
independent of the arguments from effects of invoking a callback, destroying
values of a type parameter, or calling a trait method on that type.
These requirements propagate through private helpers. For example, `text(s)`
for `s: Str` does not suspend, even though an arbitrary `Display` can.
A runner that invokes only its first callback need not suspend just because
its second callback can. Unresolved
dispatch and foreign calls are conservatively suspending unless a
checked or trusted interface guarantees otherwise. A `Drop`
implementation must have a non-suspending call graph.

A fiber that holds worker-confined state stays on its current worker
until that state and its pending cleanup are gone. The rule covers
`Mutex` guards, worker-local `Shared[T]` and `Weak[T]`, and dependent
access to those values, including state in parked stack frames,
nested calls, captures, and pending cleanup. Parking preserves the pin
and resumption respects it. Work stealing may move only fibers whose
live state and cleanup permit migration.

Freestanding profiles may run scoped work on direct OS threads or omit
task support. Long-lived work belongs to a named enclosing owner such as
a service-level `Scope`, not an unowned detached task.

## Memory spaces and transfer

Compute placement checks these facts independently.

| Fact | What checking establishes |
|---|---|
| Ownership and disjointness | Each place is initialized and each access has the required authority. Conflicting parallel accesses use supported synchronization or are proven disjoint. |
| `Send` and `Share` | Thread crossings and concurrent reads satisfy the corresponding structural marker. |
| `Space` | Every access can address its storage from the executing context. |
| `Transfer` | Values crossing spaces have a defined representation. |
| `Zeroable` | The complete all-zero representation is a valid value of a `Transfer` type. |
| Operational ceiling | Every executed operation fits the target profile. |

`Space` distinguishes `Host`, `Device`, `Workgroup`, and `Local`.
Device storage belongs to an admitted device. Host-side `DeviceSpan`
and `DeviceMutSpan` values describe launch regions. Device code reads
or writes the elements through the corresponding span. Workgroup
scratch is shared within one group. Local storage
belongs to one execution lane. A view must satisfy both addressability
and its ordinary dependency.

`Transfer` is structural. It requires defined layout and representation
across the participating spaces, including explicit bytes for any
padding. Supported scalars and aggregates of transferable fields qualify
when their complete layout is defined. Raw pointers, loans, closures,
host resources, implicit padding, and custom `Drop` are excluded,
including through aggregate components. A launch can pass a
checked device storage descriptor through the launch interface. A
specialized portable closure can execute there with individually
transferred owned capture values. Neither operation transfers a host
closure or loan as bytes. Transfer preserves an existing valid value.
It confers no field access and does not admit arbitrary bytes as a
nominal value.

`Zeroable` is a compiler-checked marker refining `Transfer`. Its
implementations come only from the built-in rules and checked derive.
Built-in numeric scalars, `bool`, and `Simd[T, N]` qualify. Fixed
`Array[T, N]` and tuples qualify when every component is `Zeroable`
and the whole representation satisfies `Transfer` and admits all
zero bytes. A struct qualifies structurally only when the struct itself is `pub`, every
field is `pub` and `Zeroable`, and the struct has a defined, padding-free
representation. A private struct or a struct with any private field requires
its defining module to opt in with `@derive(Zeroable)`, checked against the
same field and representation requirements apart from visibility.
An enum qualifies structurally only when the enum itself is `pub`, its
defined representation has a zero discriminant selecting a case with no
private fields, a `Zeroable` payload, and valid zero padding bytes if
present; a private enum or one selecting a case with private fields requires
its defining module to opt in with `@derive(Zeroable)`. Generic code uses
the declared `Zeroable` bound without rechecking the body for concrete
types.

## Operational ceilings

`portable fn` defines a common ceiling for scalar math and tensor
operations on CPU, GPU and TPU. The current runtime supports CPU and
GPU placement; [tensor targets](../stdlib/compute.md#mapping-to-a-host-result)
are reserved. Value-only SIMD operations are portable on CPU and GPU.
Masked loads and stores use the address space of their span. Host
spans supply host accesses, and device spans supply kernel accesses with
ordinary device bounds and disjointness checks. The portable ceiling
admits bounded loops and addressable local
storage. It excludes host I/O, unbounded recursion, hosted allocation,
blocking, and operations that may trap on the selected target.
`kernel[gpu] fn` adds explicit launch geometry, lane indices,
workgroup scratch, and supported collectives.

The capability ceiling of a portable function or GPU kernel is the union
of the baseline, the capabilities of its parameter and result types, and
any additional capabilities written on the declaration. The baseline
excludes `f64`, currently the only optional capability. Signature types
include aggregate fields, SIMD lanes and device span elements.

```vero,check
portable fn square[T: Real](x: T) -> T { return x * x }
portable fn precise(x: f64) -> f64 { return square(x) }
portable[f64] fn mix(a: f32, b: f32) -> f32 {
    return (a.widen.[f64]() + b.widen.[f64]()).round_to.[f32]()
}
```

Check a generic body once. `square` can use the capabilities of `T`, not
an unconditional `f64` intermediate. At a call, substitute the checked
arguments into the callee's ceiling and resolve associated types: `T.Item`
contributes the capabilities of the selected item, not of `T`. An unused
type argument contributes nothing. Thus `square` works at baseline for
`f32` and with double precision for `f64`. Ordinary host callers can use
both. The same rule lets one `kernel[gpu]` fill a `DeviceMutSpan[T]` at
either precision. Device admission depends on the concrete computation.

`precise` needs no annotation. `mix` must declare `f64` because its
signature supplies only the baseline. Rounding back to `f32` does not
remove the requirement. A baseline caller cannot call either function.
`pure portable[f64]` and `kernel[gpu, f64]` also allow double precision.
Check private intermediates, captures, defaults and all checked branches,
even unreachable ones. A trait implementation may require less than the
method's instantiated ceiling, never more.

The compiler checks a portable calculation for its declared inputs, even
if it has no callers. For unsigned integers it can bound every lane using
the element type, constants, masks, right shifts, lossless widening and
positive divisors. Each intermediate must fit **before** its result can
justify the next operation. A symbolic lane count needs no special case:

```vero,check
import std.simd.Simd

portable fn average[const N: int](a: Simd[u8, N], b: Simd[u8, N]) -> Simd[u8, N] {
    let sum = a.widen.[u32]() + b.widen.[u32]()
    return (sum / 2).exact.[u8]().or_trap()
}
```

The sum is at most 510 and the quotient at most 255. The exact conversion
therefore succeeds on every lane. Adding the bytes before widening could
overflow. A mask on a later store cannot protect that addition, and
[`select`](07-numerics-and-text.md#portable-simd) evaluates both inputs.
An ordinary host call retains the specified trap behavior. A kernel must
also establish safe access and participation independently of the value
bounds. Uploading small values doesn't narrow a `DeviceSpan[u32]`.

A free function or inherent method can declare both guarantees with
`pure portable fn`. Check each independently: `pure` does not rule out
traps, and `portable` alone does not publish a pure call contract.

Check the ceiling transitively across calls, captures, preparation, and
cleanup. An indirect call must expose an admissible interface and a
bounded target set. Reject a statically impossible placement. Runtime
capability discovery may refuse a submission before admission.

Strict scalar and floating-point rules apply across placements. A
reduction can specify a fixed tree and retain strict scalar
operations. Reassociation, implicit fusion, relaxed precision, or
flushing subnormals require an explicit policy covering the affected
operation. Placement must preserve the declared policy.

### Placement and retirement

`Real` covers floating scalars and vectors with floating lanes. Generic
addition and multiplication retain the scalar or lane rounding contract.
A strict placement request must either use the requested backend or refuse
before submission. The shape descriptor carries the ordered grid extents;
check them against launch geometry separately from aliasing and coverage.
An admitted readback protects both endpoints until a completing wait or
lexical retirement. Discarding a ticket does not retire the transfer.
Crossing exits, including cancellation paths, must establish quiescence
before an enclosing accessor releases its storage.

## Direct GPU kernels

The kernel's first parameter declares its required workgroup shape.
`gpu.Grid[const R: int, const C: int]` and `gpu.Block[R, C]` carry
positive compile-time row and column counts. `grid.block()` returns a
`gpu.Block[R, C]`. A block reports its lane as `(x, y)` with
types `(Index[C], Index[R])`. Tabulation uses checked row and column
coordinates and produces an `R`-by-`C` tile.

```vero
import std.compute.DeviceMutSpan
import std.gpu

kernel[gpu] fn square_all(grid: gpu.Grid[1, 1], mut xs: DeviceMutSpan[f32]) {
    for mut x in grid.partition(mut xs) {
        x = x * x
    }
}
```

A two-by-two transpose kernel, for example, declares
`grid: gpu.Grid[2, 2]`. Admission checks the supplied geometry against
the kernel's typed shape and device limits before enqueueing. It also
checks the geometry and span facts required by the kernel's access
proof. Every ordinary store must be in bounds and disjoint from every
unordered read or write by another lane. This includes accesses in
imported helpers, using their checked effects. For example, two lanes
with `i` equal to zero and one may not execute `xs[i] = xs[1 - i]`
without ordering, even though their destinations differ. A proof may
use checked partitions, injective index mappings, or synchronization
with the required scope and memory ordering. Reject a kernel statically
if its access proof fails under its checked admission conditions.

Sparse kernels can leave cells untouched, retaining their initialized
values. A kernel that requires full coverage publishes the geometry and
span facts it needs, checked by submission before enqueueing. A kernel
header may declare a `requires` predicate before the body, on the same
line or a new line. The predicate may use launch geometry,
span lengths, and constants. The predicate is pure host-evaluable
admission metadata, exported and checked with the kernel interface.
`grid.groups()` in the predicate yields the workgroup counts `(x, y)`
as tuple elements `.0` and `.1`.
Admission refuses a false predicate or unrepresentable extent
arithmetic without starting device work. The tiled transpose requires
`grid.groups().0 * 2 >= width and grid.groups().1 * 2 >= height`
and sufficient lengths for both spans. A `(2, 2)` grid for its 15-element
matrix fails admission even though it would have disjoint stores.

`grid.partition(mut xs)` borrows a launch-owned device span or
launch-local mutable span exclusively. Its lane slices form an exact
disjoint partition. Every index in `0..xs.len()` belongs to exactly one
lane. Empty slices are valid. Refuse a launch with no lanes when
the partitioned extent is nonempty. Each lane visits its slice using
exclusive element access. The partition's exclusive access ends after the launch has
finished using it.

`block.tabulate(|r, c| ...)` allocates bounded scratch and initializes
every cell of the `R`-by-`C` tile before publishing a read-only view
indexed by row, then column. The callback supplies a padding value or
a mask with a defined fallback for cells beyond the logical input.
Masked loads never read outside the input. Tabulation synchronizes
initialization before any lane reads the tile.

Both `block.tabulate` and `block.sync()` require workgroup-uniform
participation. The checker proves that all lanes in a group reach the
same dynamic collective sequence, including through helpers, indirect
calls with checked summaries, and loops. Lane-varying control may
reconverge before a collective. A lane-dependent early return or
individual-lane trap that could bypass either collective rejects.
A barrier orders workgroup memory as specified by its profile. It
cannot prove disjoint writes or synchronize separate workgroups.

Typed device storage is initialized before it can be read or exposed
to a kernel. `upload` transfers valid initialized elements.
`allocate_zeroed[T: Zeroable]` initializes elements with the all-zero
representation. `allocate_filled` initializes every
element from a valid supplied value. Typed readback preserves the
validity of each element, including enum discriminants and payloads.

## Admission and quiescence

Compute submission checks representation, target features, geometry, and
resource availability before admission. Pre-admission refusal returns
the actual owners and their unchanged contents. A rejected borrowed
submission releases its prepared loans. Admission transfers owners
or establishes protected loans before any worker, kernel, or DMA
request can access storage.

After admission, a launch may change storage before an error becomes
visible. Completion reports the actual state and returns or releases
protected storage only after hardware completion or proven quiescence.
Cancellation is a request until that point. Dropping a completion
handle may abandon observation. Protection then remains with the
scope or a runtime retirement operation. Borrowed storage has a
lexical completion obligation that outlives the handle and drains
before the backing storage can be reused or destroyed.

See [GPU geometry and transfer](../stdlib/compute.md#gpu-geometry-and-transfer)
for borrowed submission and `wait()`. To reuse one pass's output in a
second pass, wait for the first to complete successfully. The result can
stay on the device.
