# A · Small core

[Same three jobs](README.md). Start with a language that cannot return a
loan. See what that restriction costs before adding lifetime notation.

Functions read parameters for the duration of the call. `var` creates a
mutable local, `inout` lends exclusive access for a call, and `move` passes
an owner. Plain data copies. Resources close at scope exit. A borrowed
parameter cannot enter a stored value, a return value or a detached task.
Callbacks run during the call unless passed as owners. Generics are checked
against their declared constraints. A record has no implicit shared identity.

Errors are values. `try x` unwraps `Result` or returns the same error, with
no inferred conversion. These apps use one standard `Error` enum for input,
output and server failures. `main` returns `Result[Unit, Error]` and the
launcher checks it. The library supplies concurrency, not the grammar.

## CLI

```text
import std.io

fn main() -> Result[Unit, Error] {
    var best = Bytes[65536]()
    var input = io.stdin()
    try io.each_line(inout input, 65536, fn(line: Str) {
        if line.starts_with("WARN ") and line.bytes > best.len {
            best.replace(line)
        }
    })
    if best.len != 0 {
        try io.write_line(best)
    }
    return Ok(())
}
```

`each_line` lends a validated line to a synchronous callback. The callback
can modify its captured buffer but cannot save `line`. `replace` copies into
fixed storage and checks capacity. Here the line limit proves it fits. Zero
length means no match because a warning has at least five bytes. A reusable
decoder changes nothing. The program pays for 64 KiB of result capacity even
on empty input, plus reader scratch. A dynamically growing result would
need a fallible callback and a way to combine two sources of error.

## Library

```text
// select
pub enum Side { Left, Right }

pub fn better[T](a: T, b: T, before: fn(T, T) -> Bool) -> Side {
    if before(b, a) { return Right }
    return Left
}
```

```text
// main
import select.{better, Side}
import std.io

struct Queue { name: Text, depth: Int }

fn main() -> Result[Unit, Error] {
    let a = Queue("east", 4)
    let b = Queue("west", 4)
    let side = better(a, b, fn(x, y) { return x.depth < y.depth })
    match side {
        Left => try io.write_line(a.name)
        Right => try io.write_line(b.name)
    }
    return Ok(())
}
```

This works for a socket owner because only a tag crosses the boundary. But
`Left` identifies a position, not the original value. Change `a` to `var`
and replace it before the match: the code prints the replacement. No safety
rule detects the stale decision. A caller needing the original name must
copy it before replacement or consume it in a callback. For ten candidates
the same problem reappears as an index into a mutated collection.

## Service

```text
import std.http

fn echo(request: http.Request) -> Result[http.Response, Error] {
    let body = try Text.copy(request.path)
    return Ok(http.ok(move body))
}

fn main() -> Result[Unit, Error] {
    let policy = http.OneShot(slots: 2, head_bytes: 8192, timeout: 5.s)
    return http.serve("127.0.0.1:8080", policy, 30.s, echo)
}
```

`OneShot` implements the [service contract](README.md#3-service-echo-one-path-per-connection).
The server owns the accepted socket and its reserved slot through close,
even when no handler starts. Its capacity wait observes shutdown. A failed
body copy is a connection error. The parser can immediately reuse its
buffer after the callback. An owned copy per request is the price here.
Writing inside the handler could avoid it, but changes when the handler
returns and is not equivalent to this job.

**Pressure point:** simple rules push selection and retention into callers.
Ask whether an explicit result tag is still simple after three layers of
helpers. Count the fixed buffers, copies and duplicated match arms, not just
language constructs.
