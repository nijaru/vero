# Concurrency

## Model

Kero uses **structured concurrency** as its primary model, integrated tightly with the **region system**.

## TaskGroups (nurseries)

Concurrency is expressed through lexically-scoped `TaskGroup` blocks. A `TaskGroup` creates a hard boundary: no task spawned within the group can outlive the group itself.

- **Wait-on-exit:** when a `TaskGroup` block finishes, it implicitly waits for all child tasks to complete, or cancels them on error.
- **Safety:** because tasks are joined at the end of the block, child tasks can **safely borrow data from the parent region**. The compiler guarantees the data cannot dangle because the task is bound to the parent's lifetime.
- **`await`:** async calls within a TaskGroup use `await` to yield until the result is ready.
- **Error handling:** if any child task fails, the TaskGroup cancels remaining tasks and propagates the error.

### Async position

`async` is a property of the function type, written after the parameter list and before the return arrow (Swift-style). This scales when additional markers exist and reads as "this call yields":

```text
fn fetch(url: Str) async -> Str!NetError:
    let response = await http.get(url)?
    await response.text()
```

### TaskGroup example

```text
fn process_parallel(items: List[Str]) async -> ():
    async with TaskGroup() as group:        # group: nursery handle
        for item in items:
            # Safe to borrow 'item' because group waits for all tasks
            group.spawn(fn():
                compute(item)
            )
```

### `async let` (single-child sugar)

For the common case of awaiting a single child computation in parallel with surrounding work, `async let` binds a value whose computation runs concurrently and is awaited when first used:

```text
async let a = compute_part_a()
async let b = compute_part_b()
combine(a, b)          # both awaited here in parallel
```

`async let` desugars to a single-task TaskGroup scoped to the binding's lifetime.

## Channels

For communication between tasks that do not share a common lexical scope or region, Kero provides MPSC (Multi-Producer, Single-Consumer) channels.

- **Region isolation:** values passed through channels must be moved or copied; they cannot contain borrows referencing a stack or non-global region.
- **Creation:** `Channel[T].new()` returns a `(sender, receiver)` pair.

```text
fn producer(ch: Channel[Str]) async -> ():
    ch.send("hello")?
    ch.send("world")?
    ch.close()

fn consumer(ch: Channel[Str]) async -> ():
    while true:
        let msg = await ch.recv()?
        print(msg)

fn main() async -> ():
    let (tx, rx) = Channel[Str].new()
    async with TaskGroup() as group:
        group.spawn(fn() => producer(tx))
        group.spawn(fn() => consumer(rx))
```

## Region isolation and the v1 path

Region data is strictly non-escaping across task/channel boundaries (see [memory.md](memory.md#the-non-escaping-rule)) — crossing requires cloning/promoting to an owned value. This is sound without lifetime syntax.

**Future:** Swift 6's **region-based isolation** (the `sending` concept) shows a production path to relax this: a value may cross an isolation boundary once the compiler proves nothing else references it ("disconnection"). Combined with Spegion regions and reachability types (see `ai/research/regions-deep-dive.md`), this can permit richer borrowing across concurrency boundaries while keeping lifetimes invisible to the user. This is tracked as a research/roadmap item.

## The stance on actors

Actors are deferred to a later library/runtime layer. The initial focus is on the primitives — Tasks, TaskGroups, Channels — to ensure high performance and low runtime overhead.
