# Request arena

[main.vro](main.vro) allocates a root request and two leaf requests in one
scoped bump arena. It then builds a cyclic directed graph in a separate
dense pool and traverses it with a queue of compact node IDs.

## Expected behavior

The request tree totals ten units of work. All three allocations are
live together, then the caller drops them and resets the arena.
The graph has edges from A to B and C, B to A and D, and C to D and B.
Breadth-first discovery visits A, B, C, D in that order. Marking nodes
when enqueued keeps both cycles and the second path to D from adding
duplicates. Removing D makes its ID fail lookup even after another insertion.

## Allocation, refusal, and cleanup

`arena.try_alloc(take v)` uses a shared receiver and returns
`ArenaVal[T] ! (AllocationError, T) from arena`. Each successful
allocation occupies fresh storage, allowing it to coexist with earlier
allocations. `arena.reset()` requires `mut self`, so all dependent
owners, views, and operations must end first.

For an observable cleanup check, use this affine value with a
test hook `record_drop(id)` that records an ID without failing or suspending.

```vero
struct CountedHandle {
    id: int,
}

impl Drop for CountedHandle {
    fn drop(mut self) {
        record_drop(self.id)
    }
}

fn allocate_handle(arena: Arena) -> void ! (AllocationError, CountedHandle) {
    let offered = CountedHandle { id: 1 }
    let handle = arena.try_alloc(take offered)?
    assert(handle.id == 1)
}
```

With room for the handle, `allocate_handle` returns success and records
`[1]` when `ArenaVal[CountedHandle]` leaves its lexical scope. Reset or
destruction of the arena then frees the backing region in O(1) and
records no further events. With zero capacity, allocation returns the
actual unaccepted handle alongside `AllocationError`. The trace stays
empty while the caller keeps that handle and becomes `[1]` when the
caller drops it.

## Rejection

Insert this line after the final allocation in `request_work`, before
the code reads the three allocated requests.

```vero
arena.reset()
```

The three allocations still depend on the arena's storage. Moving the
reset after the last field read but before the drops also rejects
because the arena-backed owners are still live.

## Cost and lowering

The three request records have trivial destruction. Each 32-bit ID is a
value. Redemption validates pool identity, slot and generation. Pool
entries update in place. BFS inspects each discovered node and outgoing
edge once with a growable, contiguous queue. The program uses
`Arena.new(capacity)` and field access on the result of `try_alloc`.
It uses `Pool.new()`, `try_insert`, `get`, `entry` and `remove` for the
pool protocol. [Arena and pool contracts](../../spec/03-data-and-containers.md#scoped-arena)
