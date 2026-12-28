# 2. Ownership and views

A meter sends `name=value`. You need the name for a lookup, but you don't
need a second copy of it. Let the caller own the line and return a view.

```vero
view struct Field {
    name: Str,
    value: Str,
}

view enum Record {
    Reading(Field),
    Invalid,
}

fn parse(line: Str) -> Record from line {
    let (name, value) = line.split_once("=") ?? return .Invalid
    return .Reading(Field { name: name, value: value })
}

fn remember(mut last: Str <= name, name: Str) {
    last = name
}

fn main() {
    var line = text("west=42")?
    var last: Str = "unknown"
    match parse(line) {
        .Reading(field) => remember(mut last, field.name),
        .Invalid => print("missing separator")?,
    }
    print(last)?
    line = text("east=7")?
    print(line)?
}
```

```text
west
east=7
```

`Text` owns the bytes. A read parameter of type `Str` can borrow them
directly. `view struct` groups dependent values and `view enum` lets a
variant carry them. Neither hides the dependency. Follow the two ways it
leaves a function:

- `from line` says which input can back the **return value** of `parse`.
- `last: Str <= name` says which input can back a view **written into**
  `last`. That write can survive even if the function later fails.

A function returning `Str` from just one string can omit `from line`.
Here the result is a different type, `Record`. Declaring it as a view
allows it to hold a loan; `from line` says which input it can retain.

Move `print(last)` below the assignment to `line`. The checker rejects
the replacement because `last` still needs the old bytes. Restore the
order, or make an independent `text(last)?` before replacing the line.
Copying a `Str` alone would keep the dependency.

## Change the caller's data

A parameter `samples: [T]` borrows elements for reading. `mut samples: [T]`
lends writable elements. To store or return a range, use `view [T]` for
shared access or `view mut [T]` for an exclusive, noncopyable view.
Here the parameter types let the caller pass an array directly.

```vero
fn calibrate(mut samples: [int], offset: int) {
    for sample in mut samples {
        sample += offset
    }
}

fn first(samples: [int]) -> int? {
    return if samples.len() == 0 {
        None
    } else {
        Some(samples[0])
    }
}

fn main() {
    var data = [10, 12, 20]
    calibrate(mut data, 2)
    print(first(data) ?? 0, data[2])?
}
```

```text
12 22
```

This is **mutable value semantics**: the array has one owner and writes
through a borrowed element change that array. The call borrows the elements
without allocating. Arguments acquire access left to right. If the offset
depends on `data[0]`, read it into a local before passing `mut data`.

## Lend a place for one block

A method can expose a field for the duration of its caller's block. Here
a meter has a reading and a limit. Read the limit as you update
the reading.

```vero
struct Meter {
    value: int,
    limit: int,
    region data { value }
    region policy { limit }
}

impl Meter {
    accessor always ceiling(read(policy) self) -> read int {
        yield self.limit
    }
    fn tick(mut(data) read(policy) self) {
        if self.value < self.limit {
            self.value += 1
        }
    }
    accessor positive(mut(data) self) -> mut int {
        if self.value > 0 {
            yield mut self.value
        }
    }
}

fn main() {
    var meter = Meter { value: 0, limit: 5 }
    with limit = meter.ceiling() {
        meter.tick()
        print("limit", limit)?
    }
    if let mut value = meter.positive() {
        value += 2
    }
    print(meter.value)?
}
```

```text
limit 5
3
```

`with` requires an `always` accessor: it yields exactly once on a normal
path. Use `if let` for a conditional accessor, such as a map lookup. `value`
here names the stored integer, not a copy. The accessor resumes after
the block releases the place.

`mut(data) read(policy) self` restricts `tick` to writing the data region
and reading the policy region. Both `tick` and `ceiling` can read the
limit. A whole-receiver `mut self` would conflict with the live loan.
Regions describe access during a call; `from` describes backing afterward.

[Ownership rules](../spec/02-ownership-and-borrowing.md) · Next: [Errors and cleanup](03-errors-and-cleanup.md).
