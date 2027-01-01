# 3. Errors and cleanup

Suppose a batch must contain only nonnegative readings. Reject the first
bad field, tell the caller why, and log how far the parser got.

```vero
import std.sync.{Atomic, Shared}

enum BatchError {
    Invalid(ParseIntError),
    Overflow(NumericError),
    Negative,
}

struct Batch {
    id: int,
    released: Shared[Atomic[int]],
}

impl Drop for Batch {
    fn drop(mut self) {
        with last = self.released.inspect() {
            last.store(self.id)
        }
    }
}

fn total(line: Str) -> int ! BatchError {
    var count = 0
    let released = Shared.new(Atomic.new(0)) catch _ => trap()
    defer {
        var last = 0
        with n = released.inspect() {
            last = n.load()
        }
        let _ = print("accepted", count, "released", last)
    }
    let batch = Batch { id: 7, released: released.share() }
    defer {
        let _ = print("closing", batch.id)
    }
    var sum = 0
    for field in line.split(",") {
        let n = int.parse(field) catch e => fail .Invalid(e)
        if n < 0 {
            fail .Negative
        }
        sum = sum.try_add(n) catch e => fail .Overflow(e)
        count += 1
    }
    return sum
}

fn main() {
    match total("10,12,broken,20") {
        Ok(sum) => print("total", sum)?,
        Err(.Invalid(_)) => print("invalid number")?,
        Err(.Overflow(_)) => print("total too large")?,
        Err(.Negative) => print("negative reading")?,
    }
}
```

```text
closing 7
accepted 2 released 7
invalid number
```

`?` propagates the same error type. Here `catch` names each cause and
`fail` wraps it in the corresponding `BatchError` variant.
Try `-1` in place of `broken`:
the cleanup trace stays the same, but the last line changes.

To change an error **without leaving the function**, transform the
`Err` branch of a `Result` with `map_err`. Its counterpart `map` changes
the `Ok` branch. Even when both payloads are integers, the choice is explicit:

```vero,run
fn main() {
    let result: Result[int, int] = Err(3)
    assert(result.map(|n| n + 1) == Err(3))
    assert(result.map_err(|n| n + 1) == Err(4))
}
```

For example, `let pending = out.flush().map_err(CliError.Output)` keeps
a result to inspect after cleanup. The [constructor](../spec/06-callables-and-erasure.md#callables-and-function-values)
wraps only an error. Adding `?` propagates it; `map_err` alone never does.

## Read the trace backward from the exit

The cleanup messages are best effort: `let _ =` explicitly discards a
write failure rather than replacing the error being returned.

Vero protects the outgoing error first. Then it runs defers and destroys
initialized locals in reverse registration order. The last `defer` can
still read `batch.id`. Next `Drop` runs, then the first `defer` reads the
**final** count. This late use means moving `batch` away before exit would
leave `defer` without a value to read.

The same ordering applies on success and early `return`. A trap terminates
without unwinding. That's why the example uses `try_add` rather than
`sum += n`: overflow takes the typed `.Overflow` path and runs cleanup.

`Drop` cannot fail or suspend. Call operations such as `flush` explicitly
before leaving the scope so you can handle errors. A `Result` cannot be silently discarded.
Use `@must_use` on a function or type to require the same attention for
other values.

## Get an owner back on refusal

A failed call doesn't undo a `take`. If the caller needs the item back,
put it in the error. This queue enforces a batch limit independently of
its allocated capacity.

```vero
@must_use
struct Receipt {
    position: int,
}

fn enqueue(mut queue: List[Text], take item: Text, limit: int) -> Receipt ! Text {
    if queue.len() >= limit {
        fail item
    }
    queue.push_recover(take item) catch (_, rejected) => fail rejected
    return Receipt { position: queue.len() }
}

fn main() {
    var queue = List.[Text].new()
    queue.push(text("west")?)?
    let pending = text("east")?
    let receipt = enqueue(mut queue, take pending, 1) catch returned => {
        print("retry", returned)?
        let _ = queue.pop()
        enqueue(mut queue, take returned, 1) catch _ => return
    }
    print(receipt.position, queue[0])?
}
```

```text
retry east
1 east
```

The first call returns the original `Text`. The handler makes room and
transfers it again. `let _ =` deliberately discards the popped item.
`push_recover` returns both the cause and the item on allocation refusal.
Here the caller needs the item in either case. Ordinary `push` instead
drops the rejected item and reports just the allocation error.

[Error and cleanup rules](../spec/04-control-and-errors.md) · Next: [Generic traversal](04-generics-traits-and-iteration.md).
