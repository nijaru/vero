# Design 6 · A language you can read in three programs

A consolidated paper candidate, not the language accepted by `vero` today.
The [three jobs](README.md#same-work-same-observations) have the same inputs
and resource limits as before. Each block is a file. The `std` operations
below are proposed interfaces. Read the programs first, then try the
[edits](callback-edits.md) without looking at the answers.

## 1. Keep the longest warning

```text
import std.io.{stdin, write_line, ReadError, IoError}

enum Problem { Input(ReadError), Output(IoError) }

fn main() -> Result[Unit, Problem] {
    var input = stdin()
    var line = Text.empty()
    var best = Text.empty()

    while input.read_line(mut line, limit: 65536).map_error(Problem.Input)? {
        if line.starts_with("WARN ") and line.byte_len() > best.byte_len() {
            swap(mut best, mut line)
        }
    }

    if not best.is_empty() {
        write_line(best).map_error(Problem.Output)?
    }
    Ok(())
}
```

`read_line` replaces the destination with one validated UTF-8 line without
LF. An empty line succeeds; EOF before a new line returns `false`. A final
line needs no LF. Enforce the byte limit while reading, not after allocating
the whole record. A failed read can change the destination and advance the
source. It cannot change the winner. No output runs on that path.

`swap` exchanges two owners, not their bytes. The next read reuses the old
winner's buffer. No line beats an equal-length predecessor. The empty
sentinel works because every match starts with `WARN `. `write_line` checks
output including the final flush. Failure can leave a prefix; never replay
it automatically. No callback or lifetime notation is needed in this client.

## 2. Return the shorter queue without copying either queue

```text
// select
pub fn better[T](a: T, b: T, before: fn(T, T) -> Bool) -> view T from a, b {
    if before(b, a) { return view b }
    view a
}
```

```text
// routing
import select.better

pub struct Queue { name: Text, depth: Int }

pub fn shorter(a: Queue, b: Queue) -> view Queue from a, b {
    better(a, b, |x, y| x.depth < y.depth)
}
```

```text
// main
import routing.{Queue, shorter}
import std.io.{write_line, IoError}

fn main() -> Result[Unit, IoError] {
    let a = Queue("east", 4)
    let b = Queue("west", 4)
    let selected = shorter(a, b)
    write_line(selected.name)
}
```

Here `Queue` is a positional record constructor. Literal-only `Text` can
use static bytes. `better` calls `before` once, right against left. A tie
prints `east`. Neither queue moves, even if a new field owns a socket.
`shorter` must preserve both possible sources. Replacing either queue before
printing is invalid. Print first or explicitly clone the name and handle
allocation failure. After the last use, either queue can be replaced.

The plain callback doesn't need an error type. If depth lookup can fail,
use [the fallible adapter](design-4.md#carry-the-decision-back-to-the-three-programs).
Do not change every caller to pass a result-producing closure.

## 3. Echo the request path and record the decision

```text
// middleware
import std.http.{Request, Response}
import std.audit.{record, AuditError}

pub type Handler = fn(req: Request) -> Response from req

pub fn logged(req: Request, run: Handler) -> Result[Response, AuditError] from req {
    let reply = run(req)
    record(reply.status)?
    Ok(take reply)
}
```

```text
// main
import middleware.logged
import std.http.{Request, Response, OneShot, ServeError, serve}
import std.audit.AuditError

fn echo(req: Request) -> Response from req {
    Response(200, .Borrowed(req.path))
}

fn handle(req: Request) -> Result[Response, AuditError] from req {
    logged(req, echo)
}

fn main() -> Result[Unit, ServeError] {
    let policy = OneShot(slots: 2, head_bytes: 8192, timeout: 5.s)
    serve("127.0.0.1:8080", policy, 30.s, handle)
}
```

`Request.path` is the raw path without the query, not a decoded string.
`Response` holds a status and either borrowed bytes or an owned body. The
server invokes `handle` with a fresh request. It must keep the backing
through the write, **after** `handle` returns. Logging a status records a
decision, not delivery. Audit failure ends the connection before writing.
A failed socket write does not undo the audit. For a route that can also
fail, retain [distinct stage labels](design-3.md#service-fail-between-choosing-and-sending).

`OneShot` serves one HTTP/1.1 GET per connection, without bodies, upgrades
or keep-alive. Reserve before accepting. Hold the slot through close, even
on dispatch refusal. The five seconds start at acceptance. The earlier
server deadline interrupts capacity waits and I/O. Stop admission and drain
on expiry or fatal error. Expiry is normal; listener and dispatch failures
reach `main` after cleanup. A client failure is local. The bound covers
accepted sockets, not the OS backlog. These are library obligations, not
properties inferred from the word `serve`.

## Rules shared by all three

| Spelling | What the reader may rely on |
| --- | --- |
| `let`, `var` | Bind once or permit local mutation. Neither implicitly shares an owner. |
| `x: T`, `mut x: T`, `take x: T` | Read for the call, lend exclusive access, or transfer ownership. Named places passed to these parameters mirror `mut` and `take`. Fresh results can be consumed directly. A method's receiver mode is in its declaration. |
| `view T from a, b` | Read an existing value backed by either argument. Protect both until last use. A `from` clause also applies to a view nested in a returned record or variant. |
| `fn(T) -> R` | A callable borrowed for this call. It can be invoked repeatedly. Its environment is read by default. Passing the callback itself as `mut` permits exclusive changes to captured state, not escape or consumption. |
| `Result[T, E]` and `?` | Match an ordinary value or propagate exactly `E` from the innermost function or closure. `map_error` changes the label, not the successful value's storage. |
| `main() -> Result[Unit, E]` | The launcher reports unhandled failure and exits unsuccessfully. Ordinary return and propagation clean up remaining owners once, in reverse order. |

A result without `from` cannot create a new loan of an input. A borrowed
callback cannot export a loan of its captures, even an existing view, unless
its interface explicitly preserves the backing. Moving a value
that already contains a view preserves its original dependency. A generic
wrapper must preserve it too. An operation can always return an independent
owner instead. Read access is not a promise of purity: a callback may log,
fail or use an explicitly shared service.

**What changed:** no universal traversal protocol, no new callback keywords,
no implicit error conversions, and no ordinary requirement to understand
tasks. The remaining question is whether the public contracts let a reader
predict the [callback edits](callback-edits.md) without special cases.
