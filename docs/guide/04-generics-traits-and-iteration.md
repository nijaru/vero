# 4. Generics, traits and iteration

A list, a span and a range can all supply readings. Ask for the operation
you need instead of a particular container.

```vero
import std.collections.Each

fn above(xs: some Each[int], floor: int) -> int {
    xs.filter(|n| n > floor).fold(0, |count, n| count + 1)
}

fn add(take sum: int, n: int) -> int ! NumericError {
    sum.try_add(n)?
}

fn total(xs: some Each[int]) -> int ! NumericError {
    xs.try_fold(0, add)?
}

fn main() {
    var samples = List.of(10, 12, 20)
    for mut n in samples {
        n += 1
    }
    print(above(samples, 12), above(10..15, 12))?
    let sum = total(samples.span()) catch _ => {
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

`some Each[int]` introduces an unnamed generic parameter. The caller
chooses its concrete type. Write a named parameter such as `[S: Each[int]]`
when you need to refer to that same type again. Vero checks a generic
body against the declared bounds, so it can't assume that `xs` has a
`len()` method just because a list does.

`filter` borrows `floor` through the closure `|n| n > floor`. It passes
matching readings to `fold` without collecting them into another list.
`fold` starts at `0` and adds one for each match.
`try_fold` stops at the first failed addition. For this infallible source,
`?` propagates the addition error directly.

## Choose a loop by what happens to the source

| Loop head | Trait | What the body gets |
| --- | --- | --- |
| `for n in xs` | `Each` | Read access to an item. |
| `for mut n in xs` | `EachMut` | Exclusive access to the stored item. |
| `for n in take xs` | `EachTake` | An owned item. Exiting early drops the remaining items. |
| `for line in mut cursor` | `EachStream` | One step of a writable cursor, which can resume after a break. |

A cursor must resume just past the last item it offered. Advance its
position **before** calling `visit`, then honor `.Stop` immediately.

```vero
import std.collections.EachStream

struct Cursor {
    next: int,
    end: int,
}

impl EachStream[int] for Cursor {
    fn each_stream(mut self, visit) {
        while self.next < self.end {
            let n = self.next
            self.next += 1
            if let .Stop = visit(n) {
                return
            }
        }
    }
}

fn main() {
    var ids = Cursor { next: 1, end: 4 }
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

The `impl` gets the callback signature from the trait. `break` makes
`visit` return `.Stop`. A file cursor may reuse the same bytes on its
next step, so finish with a lent line inside the loop or copy what must
survive. A fallible traversal also needs `?` or `catch` on the loop
expression. See the [streaming processor](../specimens/streaming-processor/README.md).

To report progress on every exit, put `defer { report(count) }` in the
function that runs the loop. It runs after the cursor finishes cleanup,
even if the loop body returns early. Putting the same callback in
`each_stream` can fail to check: a callback could start another traversal
while the producer is still handling `.Stop`.

## Separate the decision from the action

A sensor emits a new peak only when a reading beats every earlier one.
The comparison is pure. The caller decides what to do with a new peak.

```vero
pure fn improves(old: int?, next: int) -> bool {
    if let Some(value) = old {
        next > value
    } else {
        true
    }
}

fn peaks(samples: Span[int], report: (int) -> void) via report {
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
    peaks(samples.span(), |_| {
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
        n + self.by
    }
}

fn calibration() -> opaque Adjust {
    Offset { by: 2 }
}

fn measure(rule: dyn Adjust, raw: int) -> int {
    rule.apply(raw)
}

fn make_scale(factor: int) -> opaque own (int) -> int {
    own |n| n * factor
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
- The `own` closure carries its copy of `factor` out of `make_scale`. An
  escaping closure cannot rely on a loan into a departed stack frame.
- `...T: Display` checks each argument separately. `...fields` forwards
  the read-only pack in order, so a string and two integers can share one
  row without conversion to a common element type.

Next: [Split a program into modules](05-modules-and-projects.md).
