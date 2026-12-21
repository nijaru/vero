# 3. Errors and cleanup

Suppose a batch must contain only nonnegative readings. Reject the first
bad field, tell the caller why, and log how far the parser got.

```vero
enum BatchError {
    @from Invalid(ParseIntError),
    @from Overflow(NumericError),
    Negative,
}

struct Batch {
    id: int,
}

impl Drop for Batch {
    fn drop(mut self) {
        let _ = print("released", self.id)
    }
}

fn total(line: Str) -> int ! BatchError {
    var count = 0
    defer {
        let _ = print("accepted", count)
    }
    let batch = Batch { id: 7 }
    defer {
        let _ = print("closing", batch.id)
    }
    var sum = 0
    for field in line.split(",") {
        let n = int.parse(field)?
        if n < 0 {
            fail .Negative
        }
        sum = sum.try_add(n)?
        count += 1
    }
    sum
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
released 7
accepted 2
invalid number
```

`?` propagates the same error type by default. Here it wraps a
`ParseIntError` in `.Invalid` because that variant declares `@from`.
`fail` constructs a failure explicitly. Try `-1` in place of `broken`:
the cleanup trace stays the same, but the last line changes.

Use `@from` for a cause that means the same thing everywhere. When
reading and writing can both fail with `IoError`, name the stage at the
call: `out.flush().map_err(CliError.Output)?`. The [constructor](../spec/06-callables-and-erasure.md#callables-and-function-values)
wraps only the error. Use `catch` when the diagnostic also needs the file
name, line number or other local context.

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
while you can still handle errors. A `Result` cannot be silently discarded.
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
    Receipt { position: queue.len() }
}

fn main() {
    var queue = List.of(text("west")?)?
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
