# 1. A tour of Vero

Save this program as `main.vro`. It adds meter readings, skips blank fields
and reports malformed input. A missing reading and a broken one have
separate paths through the program.

```vero
import std.io.IoError

fn reading(field: Str) -> int? ! ParseIntError {
    if field.is_empty() {
        return None
    }
    return Some(int.parse(field)?)
}

fn collect(mut values: List[int], line: Str) -> ! IoError {
    for field in line.split(",") {
        let value = reading(field) catch _ => {
            print("bad reading:", field)?
            continue
        }
        values.push(value ?? continue) catch _ => fail .Allocation
    }
}

fn report(take values: List[int]) -> ! IoError {
    var sum = 0
    let count = values.len()
    for value in take values {
        sum += value
    }
    let unit = match count {
        1 => "reading",
        _ => "readings",
    }
    print(count, unit, end: ": ")?
    print("total", sum, sep: "=")?
}

fn main() {
    var values = List.[int].new()
    collect(mut values, "10,,bad,12,20")?
    report(take values)?
}
```

```sh
vero check main.vro
vero fmt --check main.vro
vero run main.vro
```

```text
bad reading: bad
3 readings: total=42
```

## Follow a field

Start at `fn main()`. `var` creates a writable binding. `let` fixes a
binding, as in `let count = values.len()`. The compiler infers both types.
`List[int]` owns a growable sequence of integers. `Str` reads UTF-8 bytes;
`split` lets `for` visit each field without copying those bytes.

Read `int? ! ParseIntError` from the outside in. The outer type is
`Result[Option[int], ParseIntError]`. Writing `!` lets `reading` return
a success value directly: `return None` and `return Some(int.parse(field)?)`
both supply the `Option[int]` without an explicit `Ok`.

| Field | Inside `reading` | Inside `collect` |
| --- | --- | --- |
| `10` | `?` extracts the parsed integer. `Some` marks it present. | Append `10`. |
| Empty | The `if` returns `None`, a successful absence. | `??` evaluates its fallback, `continue`. |
| `bad` | `?` propagates the parse error. | `catch` handles it and skips to the next field. |

`_` ignores the error payload. In a `match` pattern it also matches any
remaining case. The arms must cover every possibility. Here `match`
produces the string to print. `print` separates arguments with a space
and ends with a newline unless you set `sep:` or `end:`. Writing can
fail, so `print(...)?` propagates an output error just like a parse error.

## Who can still use the list?

`collect` gets exclusive access with `mut` and appends in place. If the list
cannot grow, it reports `IoError.Allocation`. On return, `main` still owns
the list. `report` takes that owner and gives it
to the traversal. That's why it reads the count **before** `for`. A plain
`for value in values` would only read the list.

Try a `for` with a boolean condition. It counts
how many times a batch must double to fit 17 readings.

```vero
fn main() {
    var capacity = 4
    var steps = 0
    for capacity < 17 {
        capacity *= 2
        steps += 1
    }
    print(steps, capacity)?
}
```

```text
3 32
```

Next: [Lend part of a value](02-ownership-and-views.md).
