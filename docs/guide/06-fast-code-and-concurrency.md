# 6. Fast code and concurrency

Start with the work a batch repeats. Does each lookup allocate a key?
Does a scan need every field? How many times does a report write to the
OS? Change one cost at a time and measure on representative input.

## Reserve before borrowing

```vero
fn main() {
    var samples = List.[int].with_capacity(3)?
    var totals = Map.[Text, int].with_capacity(2)?
    for (name, value) in [("west", 10), ("east", 12), ("west", 20)] {
        samples.push(value)?
        if let mut sum = totals.entry(name) {
            sum += value
        } else {
            totals.insert(text(name)?, value)?
        }
    }
    print(samples.len(), totals.get("west") ?? 0)?
}
```

```text
3 30
```

`new()` starts empty without allocating storage. `with_capacity(n)?`
reserves room for at least `n` items up front.
`reserve(k)?` makes room for `k` **additional** items. Growth may move
them, so reserve before taking a span or borrowing a map entry.
`Map[Text, int]` owns its keys but accepts a zero-copy `Str` probe.
Here only a miss builds a `Text`. The tradeoff is a second lookup on
insertion. If you already own the key, consider
[`entry_or_insert`](../stdlib/collections.md#map-entries) to probe once.
In `with mut n = counts.entry_or_insert(key, 0) { n += 1 }?`, the final
`?` propagates allocation refusal.

## Scan a column and mask the tail

`Table` uses a struct-of-arrays (SoA) layout: push complete rows, then read a
contiguous column without loading the other fields. This batch has three
readings for a four-lane computation.

```vero
import std.simd.Simd

struct Reading {
    station: int,
    value: i32,
}

fn main() {
    var rows = Table.[Reading].with_capacity(3)?
    rows.push(Reading { station: 1, value: 10 })?
    rows.push(Reading { station: 2, value: 12 })?
    rows.push(Reading { station: 1, value: 20 })?
    let values = rows.value
    let lanes = Simd.[i32, 4].load_or(values, 0, 0)
    print((lanes > 11).select(lanes, 0).reduce_sum())?
}
```

```text
32
```

`load_or` never reads a fourth element. It substitutes zero, which
also fails the threshold test. `select` keeps 12 and 20. End column loans
before pushing more rows. SIMD describes lane behavior, not a guarantee of
one machine instruction. Checked sums can still trap on intermediate
overflow. Compare against scalar code before choosing a lane width.

A zero fill works for that sum, but what if you want to **count zeros**?
Use `load_partial` and exclude the padding from the comparison result.

```vero
import std.simd.Simd

fn main() {
    let readings = [10i32, 0, 20]
    let (lanes, active) = Simd.[i32, 4].load_partial(readings, 0, 0)
    print(((lanes == 0) & active).count())?
}
```

```text
1
```

Without `& active`, the comparison would count two zeros: the reading and
one fill lane.

## Guard a caller-selected width

`simd_chunks` needs a width in `1..=64`. A `comptime if` proves that bound
inside the vector branch. Here a caller can pass `0` to request a scalar scan.

```vero
fn zeros[const W: int](xs: [i32]) -> int {
    var count = 0
    comptime if W >= 1 and W <= 64 {
        let (chunks, tail) = xs.simd_chunks.[W]()
        for v in chunks {
            count += (v == 0).count()
        }
        for x in tail {
            if x == 0 {
                count += 1
            }
        }
    } else {
        for x in xs {
            if x == 0 {
                count += 1
            }
        }
    }
    return count
}

fn main() {
    let xs: Array[i32, 3] = [0, 1, 0]
    print(zeros.[2](xs), zeros.[0](xs))?
}
```

```text
2 2
```

Width two counts one zero in a full group and one in the tail. Width zero
uses only the scalar loop.

## Choose a storage lifetime

Use an `Arena` for data that expires together, such as a parsed batch.
Use a `Pool` when items leave independently and callers need IDs that
can't silently refer to a replacement.

```vero
import std.mem.{Arena, Pool}

struct Sample {
    value: int,
}

fn main() {
    var scratch = Arena.new(256)?
    let sample = scratch.alloc(Sample { value: 42 })?
    var saved = Pool.[int].new()
    let id = saved.insert(sample.value) catch _ => return
    scratch.reset()
    print(saved.remove(id) ?? 0)?
    print(saved.get(id).is_none())?
}
```

```text
42
true
```

The pool gets an independent integer. The arena capacity is in bytes,
and `reset` reclaims the region only after dependent uses finish. If the
payload needs destruction, end its scope or call `drop(take sample)`
first. Removing from the pool invalidates the ID even if a later insert
reuses the slot.

## Buffer I/O and stream formatting

Run this example with `printf '42\n' | vero run main.vro`. It reports the
byte count and the first byte of the first chunk in hexadecimal.

```vero
import std.buffer
import std.fmt
import std.io.{Output, stdin}

fn main() {
    var input = buffer.Reader.new(stdin(), 4096)?
    var out = buffer.stdout(4096)?
    var chunk: Array[u8, 64] = [0; 64]
    let n = input.read_line(mut chunk)?
    if n > 0 {
        print("bytes", n, "first", fmt.radix(chunk[0], 16), to: mut out)?
    }
    out.flush()?
}
```

Input:

```text,stdin
42
```

Output:

```text
bytes 3 first 34
```

`read_line` includes the newline if it fits. A full chunk can be part of
a longer line. `4` is byte `0x34`. The `std.fmt` adapter renders directly
to the sink without building a formatted string. `Writer` can accept data
before the OS sees it. Dropping it discards pending bytes. Flush explicitly;
if you need to resume after a partial failure, start with an
[exact progress writer](../stdlib/io.md#exact-write-progress) instead.

## Receive a batch from a task

In a hosted program, `scope` waits for the tasks it admits. A bounded
channel limits how many owners can queue up. Here the task builds a list
and transfers it to the caller, which computes the total.

```vero
import std.sync.Channel

fn main() {
    var (tx, rx) = Channel.[List[int]].bounded(1) catch _ => return
    scope work {
        work.spawn(own || {
            let batch = List.of(10, 12, 20) catch _ => return
            tx.send(take batch) catch _ => return
        }) catch _ => return
        let batch = rx.recv() catch _ => return
        if let Some(values) = batch {
            var sum = 0
            for n in values {
                sum += n
            }
            print(sum)?
        }
    }
}
```

```text
42
```

`spawn` can refuse admission. Handle that before waiting for a message.
A full channel waits for room. A closed, drained channel returns `None`.
A refused `send` returns the unsent item inside its error; the example
chooses to drop it. A refused `spawn` instead destroys prepared owned
captures. On an early return the scope requests cancellation and waits
for admitted tasks to finish before releasing their borrowed storage.
See [channels](../stdlib/sync.md#bounded-channels) for endpoint cleanup.

## Keep a batch if admission fails

Pass the batch directly to `spawn` if you need it back on refusal.
The task takes the batch only on admission. A batch moved into the
closure's captures instead would be dropped on refusal.

```vero
fn total(take batch: List[int]) -> int ! (SpawnError, List[int]) {
    return scope jobs {
        let worker = jobs.spawn(take batch, |values| {
            var sum = 0
            for n in values {
                sum += n
            }
            return sum
        })?
        (take worker).join()
    }
}

fn main() {
    match total(List.of(10, 12, 20)?) {
        Ok(sum) => print(sum)?,
        Err((_, pending)) => print("not started", pending.len())?,
    }
}
```

```text
42
```

Only the explicit input comes back. A separate owner moved into the
closure is dropped on refusal. For a view borrowed from an outer scope,
capture it normally so the scope protects its backing through drain.

## Keep foreign calls small

A C function may rely on a condition its type doesn't express. `strlen`
requires a readable NUL-terminated string. This call uses a literal with
an explicit terminator and the target's C types.

```vero
import std.ffi.{CChar, CSize, Ptr}

extern "C" fn strlen(s: Ptr[CChar]) -> CSize

fn main() {
    let name = b"west\0"
    let n = unsafe {
        strlen(name.as_ptr().cast.[CChar]())
    }
    print(n)?
}
```

```text
4
```

`extern "C"` specifies the ABI. `unsafe` marks the call where you must
justify the pointer's validity. An arbitrary `Str` need not have a
terminator and may contain an interior NUL. For Vero text, use `len()`.

For larger programs, follow the [physics table](../../tests/specimens/physics-table/README.md)
or the [KV server](../../tests/specimens/kv-server/README.md). [Back to Learn Vero](README.md).
