# Request arena

[main.vro](main.vro) allocates a root request and two leaf requests in one
scoped bump arena. It then builds a cyclic directed graph in a separate
dense pool and traverses it with a queue of compact node IDs.

## Expected behavior

Run `vero run main.vro` here. Success is silent. `request_work` adds two
units for the root, three for parsing and five for serving. All three
allocations are live together. Their loans end at last use, so the caller
can reset the arena after computing the total.

The graph has edges from A to B and C, B to A and D, and C to D and B.
`breadth_first` borrows the graph without marking nodes. A walk from A
returns A, B, C, D. A second walk on the same graph, this time from C,
returns C, D, B, A. Each walk records IDs in a fresh set as it enqueues
them, so cycles and the second path to D cannot duplicate a visit.
Removing D makes its ID fail lookup even after another insertion.

## Allocation, refusal, and cleanup

`arena.alloc` borrows the arena for reading. On success it transfers
the request into fresh storage and returns an `ArenaVal[Request]` backed
by the arena. If the request does not fit, `alloc` drops it and
`request_work` reports `.ArenaFull`. `Arena.new` refusal is mapped explicitly
with `catch err => fail .Storage(err)`. Use `alloc_recover` to retry with the same input.
`arena.reset()` requires `mut self`, so all dependent loans and
outstanding operations must end first. `ArenaVal[Request]` has trivial
drop, so its loan can end at last use while the binding is still in scope.

For a value with a destructor, the loan lasts through cleanup. Save this
example as `drop.vro` and run `vero test drop.vro`:

```vero
struct CountedHandle {
    drops: Arc[Atomic[int]],
}

impl Drop for CountedHandle {
    fn drop(mut self) {
        with count = self.drops.inspect() {
            count.fetch_add(1);
        }
    }
}

test "only the current owner drops the handle" -> ! AllocationError {
    let drops = Arc.new(Atomic.new(0))?
    var arena = Arena.new(256)?
    {
        let handle = arena.alloc(CountedHandle { drops: drops.share() })?
        with count = drops.inspect() {
            assert(count.load() == 0)
        }
    }
    arena.reset()
    with count = drops.inspect() {
        assert(count.load() == 1)
    }
    let full = Arena.new(0)?
    let Err((_, refused)) = full.alloc_recover(CountedHandle { drops: drops.share() }) else {
        assert(false)
        return
    }
    with count = drops.inspect() {
        assert(count.load() == 1)
    }
    drop(take refused)
    with count = drops.inspect() {
        assert(count.load() == 2)
    }
}
```

The first handle increments the counter when it leaves the inner block.
Reset makes the storage available again without running the destructor a
second time. The zero-capacity arena returns the unaccepted handle. Its
destructor runs only when the caller drops it.

## Rejection

Insert this line after the final allocation in `request_work`, before
the code reads the three allocated requests.

```vero
arena.reset()
```

The three allocations still depend on the arena's storage at that
point. The existing reset after the last field read is accepted.

## Cost and lowering

The three request records have trivial destruction. Each 32-bit ID is a
value. Redemption validates pool identity, slot and generation. Pool
entries update in place through `entry` when linking nodes. The walk
inspects each reachable node and outgoing edge once. A head index advances
through the list without removing entries, so the queue doubles as the
returned visit order. The list and set each store one ID per visited node.
See the [arena and pool contracts](../../../docs/spec/03-data-and-containers.md#scoped-arena).
