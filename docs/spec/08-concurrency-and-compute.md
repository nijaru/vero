# 8. Concurrency and Compute

Examples in this chapter specify Clean-Slate Vero source.

## Thread safety and synchronization

`Send` permits ownership and destruction to cross a thread boundary.
`Share` permits concurrent shared reads across threads. The checker
derives both structurally through fields, variants, and callable captures.
Generic code uses declared bounds. Cross-thread exclusive access requires
`Send` for the accessed value and a disjoint loan. Cross-thread shared
access requires `Share`. An opaque or erased interface publishes the
markers its callers can rely on.

- `Shared[T]` and `Weak[T]` are worker-local and `!Send`. Even an
  owned handle cannot transfer to another worker.
- `Arc[T]` owns shared storage with an atomic reference count. `.share()`
  explicitly retains another handle. `Arc[T]` is `Send` and `Share` when
  `T` is both, since the final handle can destroy the value on any thread.
- `Mutex[T]` is `Send` and `Share` when `T: Send`. A lock grants
  exclusive access through a dependent, thread-confined guard. Release
  ends that access. The guard cannot move to a different worker thread.
- `Atomic[T]` is `Send` and `Share` for supported scalar types.
  Its default operations are sequentially consistent. Weaker ordering
  uses an explicit operation or argument.

<a id="structured-concurrency-scope-and-spawn"></a>

## Structured concurrency

`scope s { ... }` registers work with a lexical scope.
`s.spawn(task) -> TaskHandle[R] ! SpawnError` accepts a
[registrar-bound task callable](06-callables-and-erasure.md#registrar-bound-task-callables)
returning `R`. It can run at most once. The checker proves that borrowed
storage survives the drain of this particular `s`. Owned captures and values accessed exclusively across
workers require `Send`. Shared captures require `Share`. Exclusive
loans must be disjoint from concurrent access, including access by the
parent. Checked splits of `MutSpan` and disjoint named struct
`region`s can establish disjointness.

```vero
fn bump_pair(mut xs: MutSpan[u32]) -> void ! SpawnError {
    var halves = xs.split_at(1)
    scope s {
        s.spawn(|| { halves.0[0] = halves.0[0].wrapping_add(1) })?
        s.spawn(|| { halves.1[0] = halves.1[0].wrapping_add(1) })?
    }
}
```

For two or more elements, each task can update its half while both
loans are active. Argument preparation follows ordinary acquisition
order. On admission the registrar acquires the prepared callable and
protects its captures before any task code executes. Admitted capture
loans are held through the drain of `s`, including task cleanup.
`SpawnError` reports admission refusal. On refusal no task code runs,
the prepared environment's initialized owned captures are dropped, and
prepared capture loans are released. Moves already completed during
preparation remain completed.

On every ordinary exit from the scope, save any outgoing payload, then
run scope-local cleanup with task loans still protected and drain all
admitted tasks. Anything a task borrows must survive that drain. Outer
cleanup and reuse follow it. A result delivered to a different thread
requires `Send`. Unobserved results are destroyed before drain completes.
Dropping a `TaskHandle` only abandons observation.

### Suspension and worker affinity

Hosted scopes run on a work-stealing M:N scheduler with stackful fibers.
Hosted I/O can park the current fiber on OS completion or readiness
using backends such as `io_uring` and `kqueue`. The hosted scheduler is
designed for 100,000 or more concurrent network connections given
sufficient host resources. Ordinary calls can suspend without
`async` or `await` annotations.

Module interfaces export a checked `may_suspend` fact. This effect
covers transitive calls, scope drains, implicit destruction, and
deferred cleanup. Indirect, generic, erased, and foreign calls are
conservatively suspending unless their checked or trusted interface
guarantees that all possible targets are non-suspending. A `Drop`
implementation must have a non-suspending call graph.

A fiber that holds worker-confined state stays on its current worker
until that state and its pending cleanup are gone. The rule covers
`Mutex` guards, worker-local `Shared[T]` and `Weak[T]`, and dependent
access to those values, including state in parked stack frames,
nested calls, captures, and pending cleanup. Parking preserves the pin
and resumption respects it. Work stealing may move only fibers whose
live state and cleanup permit migration.

Freestanding profiles may run scoped work on direct OS threads or omit
task support. A detached task requires an `own` callable with `Send`
captures that can outlive the caller independently.

## Memory spaces and transfer

Compute placement checks these facts independently.

| Fact | What checking establishes |
|---|---|
| Ownership and disjointness | Each place is initialized and each access has the required authority. Parallel writes are disjoint or use supported synchronization. |
| `Send` and `Share` | Thread crossings and concurrent reads satisfy the corresponding structural marker. |
| `Space` | Every access can address its storage from the executing context. |
| `Transfer` | Values crossing spaces have a defined representation. |
| Operational ceiling | Every executed operation fits the target profile. |

`Space` distinguishes `Host`, `Device`, `Workgroup`, and `Local`.
Device storage belongs to an admitted device. A host-side `DeviceSpan`
can describe a launch region but cannot read or write device bytes
directly. Workgroup scratch is shared within one group. Local storage
belongs to one execution lane. A view must satisfy both addressability
and its ordinary dependency.

`Transfer` is structural. It requires defined layout and representation
across the participating spaces, including explicit bytes for any
padding. Supported scalars and aggregates of transferable fields qualify
when their complete layout is defined. Raw pointers, loans, closures,
host resources, and implicit padding are excluded. A launch can pass a
checked device storage descriptor through the launch interface. A
specialized portable closure can execute there with individually
transferred owned capture values. Neither operation transfers a host
closure or loan as bytes.

## Operational ceilings

`portable fn` admits portable scalar math and tensor operations for CPU,
GPU, and TPU. Its ceiling admits bounded loops and addressable local
storage. It excludes host I/O, unbounded recursion, hosted allocation,
blocking, and operations that may trap on the selected target.
`kernel[gpu] fn` adds explicit launch geometry, lane indices,
workgroup scratch, and supported collectives.

Check the ceiling transitively across calls, captures, preparation, and
cleanup. An indirect call must expose an admissible interface and a
bounded target set. Reject a statically impossible placement. Runtime
capability discovery may refuse a submission before admission.

Strict scalar and floating-point rules apply across placements. A
reduction can specify a fixed tree while retaining strict scalar
operations. Reassociation, implicit fusion, relaxed precision, or
flushing subnormals require an explicit policy covering the affected
operation. Placement must preserve the declared policy.

## Direct GPU kernels

The kernel's first parameter declares its required workgroup shape.
`gpu.Grid[const R: int, const C: int]` and `gpu.Block[R, C]` carry
positive compile-time row and column counts. `grid.block()` returns a
`gpu.Block[R, C]`. A block reports its lane as `(x, y)` with
types `(Index[C], Index[R])`. Tabulation uses checked row and column
coordinates and produces an `R`-by-`C` tile.

```vero
kernel[gpu] fn square_all(grid: gpu.Grid[1, 1], mut xs: DeviceSpan[f32]) {
    for mut x in grid.partition(mut xs) {
        x = x * x
    }
}
```

A two-by-two transpose kernel, for example, declares
`grid: gpu.Grid[2, 2]`. Admission checks the supplied geometry against
the kernel's typed shape and device limits before enqueueing. It also
checks the geometry and span facts required by the kernel's checked
proof of destination injectivity for ordinary parallel stores. Admit
only if every active store is in bounds and distinct lanes cannot
write the same destination. A proof may use checked partitions or an
injective index mapping over the admitted geometry. Reject unproved
kernels statically when the required facts cannot be expressed as
checked admission conditions. Refuse incompatible launches before any
device work starts.

`grid.partition(mut xs)` borrows a launch-owned device span or
launch-local mutable span exclusively. Its lane slices form an exact
disjoint partition. Every index in `0..xs.len()` belongs to exactly one
lane. Empty slices are valid. Refuse a launch with no lanes when
the partitioned extent is nonempty. Each lane visits its slice using
`EachMut`. The partition's exclusive access ends after the launch has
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
`allocate_zeroed` requires a `Transfer` type whose all-zero
representation is valid. `allocate_filled` initializes every
element from a valid supplied value. Typed readback preserves the
validity of each element, including enum discriminants and payloads.

## Admission and quiescence

Submission checks representation, target features, geometry, and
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

See [submission and dependent passes](../stdlib.md#owned-submission-and-dependent-passes)
for library completion operations.
