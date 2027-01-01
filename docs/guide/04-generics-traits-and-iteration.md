# 4. Generics, traits and iteration

A list and an array can both lend readings. Ask for a range when you
need contiguous elements, and a cursor when you need successive steps.

```vero
fn above(xs: [int], floor: int) -> int {
    var count = 0
    for n in xs {
        if n > floor {
            count += 1
        }
    }
    return count
}

fn total(xs: [int]) -> int ! NumericError {
    var sum = 0
    for n in xs {
        sum = sum.try_add(n)?
    }
    return sum
}

fn main() {
    var samples = List.from([10, 12, 20])?
    for n in mut samples {
        n += 1
    }
    print(above(samples, 12), above([10, 11, 12, 13, 14], 12))?
    let sum = total(samples[..]) catch _ => {
        print("overflow")?
        return
    }
    print(sum)?
    for n in take samples {
        print(n)?
    }
}
```

```text
2 2
45
11
13
21
```

`for n in samples` reads the items. `for n in mut samples` lends each
place exclusively. `for n in take samples` consumes the list; an early
exit drops the remaining items. `total` stops on the first failed addition.

## Resume a cursor

`Cursor[int]` supplies one integer at a time. A generic consumer can
require `[C: Cursor[int]]` without knowing how `C` stores its position.
Advance before returning an item so the next traversal resumes just past it:

```vero
struct Ids {
    pos: int,
    end: int,
}

impl Cursor[int] for Ids {
    fn next(mut self) -> int? {
        if self.pos >= self.end {
            return None
        }
        let n = self.pos
        self.pos += 1
        return Some(n)
    }
}

fn main() {
    var ids = Ids { pos: 1, end: 4 }
    for id in mut ids {
        print("first", id)?
        break
    }
    for id in mut ids {
        print("next", id)?
    }
}
```

```text
first 1
next 2
next 3
```

`break` stops asking for items. You can also call `ids.next()` yourself.
If your type has a `next` method but doesn't implement `Cursor`, use
`for let Some(id) = ids.next() { ... }` to call it explicitly.
For `for step in file.lines()`, `let line = step?` checks each read.
End of input is `None`, not an error. A file cursor may reuse its bytes on the
next step. Finish with a borrowed line before advancing or copy what must
survive. See the [streaming processor](../../tests/specimens/streaming-processor/README.md).

## Separate the decision from the action

A sensor emits a new peak only when a reading beats every earlier one.
The comparison is pure. The caller decides what to do with a new peak.

```vero
pure fn improves(old: int?, next: int) -> bool {
    return if let Some(value) = old {
        next > value
    } else {
        true
    }
}

fn peaks(samples: [int], report: (int) -> void) via report {
    var best: int? = None
    for i in 0..samples.len() {
        let value = samples[i]
        if improves(best, value) {
            best = Some(value)
            report(value)
        }
    }
}

fn main() {
    let samples = [3, 7, 7, 2]
    var count = 0
    peaks(samples, |_| {
        count += 1
    })
    print(count)?
}
```

```text
2
```

`via report` lets the callback update the caller's counter. Adding a
print inside `peaks` itself would fail the check. Reporting every peak
twice would still satisfy `via`, so test the count separately. See the
[current restrictions](../spec/06-callables-and-erasure.md#action-restrictions).

## Choose where to hide a type

A trait names the behavior. An `impl` supplies it for a concrete type.
Here a factory hides the calibration formula, and a reporting function
can use any implementation at runtime.

```vero
trait Adjust {
    fn apply(self, n: int) -> int
}

struct Offset {
    by: int,
}

impl Adjust for Offset {
    fn apply(self, n: int) -> int {
        return n + self.by
    }
}

fn calibration() -> opaque Adjust {
    return Offset { by: 2 }
}

fn measure(rule: dyn Adjust, raw: int) -> int {
    return rule.apply(raw)
}

fn make_scale(factor: int) -> (int) -> int {
    return take(factor) |n| n * factor
}

import std.io.IoError

fn row[...T: Display](fields: ...T) -> ! IoError {
    print(...fields, sep: ",")?
}

fn main() {
    let rule = calibration()
    let scale = make_scale(10)
    let value = measure(rule, 40)
    row("west", value, scale(value))?
}
```

```text
west,42,420
```

- `opaque Adjust` lets the producer choose one concrete result type and
  expose only its bounds. A caller can use it without knowing `Offset`.
- `dyn Adjust` selects the implementation at runtime. `measure` borrows
  the rule. To store different implementations together, use owners such
  as `Box[dyn Adjust]`.
- The `take(factor)` closure carries its copy of `factor` out of `make_scale`. An
  escaping closure cannot rely on a loan into a departed stack frame.
- `...T: Display` checks each argument separately. `...fields` forwards
  the read-only pack in order, so a string and two integers can share one
  row without conversion to a common element type.

Next: [Split a program into modules](05-modules-and-projects.md).
