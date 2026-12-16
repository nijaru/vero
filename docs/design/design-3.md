# Design 3 · Failure is a value, propagation is control flow

Paper candidate. [The comparison](failure.md) found a reason to preserve
error **origin**, but not yet a reason for a second function signature.
Try ordinary `Result` values and a single `?` operator across all three
[shared jobs](README.md#same-work-same-observations). Keep borrowing by
default, explicit `mut` and `take`, and [published result sources](design-2.md#rules-to-read-the-programs).

## What a call means

```text
let outcome = read()    // Keep the result, including any error.
let value = read()?     // Continue with the value, or return the error.
```

`read()` runs once in either line. `?` consumes its operand. For a named
owner write `(take outcome)?`. On `Ok` it yields the payload. On `Err`
it returns that same error from the innermost function or closure, with
ordinary cleanup. The enclosing success type can differ. The error type
must match exactly. No conversion search, implicit clone or rollback.
A discarded `Result` is a diagnostic; matching it or explicitly abandoning
it is a decision. A fallible entry point returns `Result[Unit, E]` where
`E` can be reported. The launcher reports failure and exits unsuccessfully.

`map_error` is a library operation. It consumes a result, calling its
converter only on a moved error. A variant constructor can serve as that
converter. On success it forwards the original value **with its backing
dependencies**, without copying it. This last rule is the difficult part.

```text
// Ordinary library code, not a special case in the checker.
pub fn map_error[T, E, F](take self: Result[T, E], convert: fn(take E) -> F)
    -> Result[T, F] {
    match take self {
        Ok(value) => Ok(take value)
        Err(error) => Err(convert(take error))
    }
}
```

A moved `T` carries its existing dependencies, even through a generic
container. No new borrow of the consumed `self` is possible. This narrows
[Design 2](design-2.md)'s “no `from` means independence” rule: no **new**
dependency on a borrowed parameter. Otherwise a generic identity function
could turn a view into an owner. The checker must either preserve this fact
through the public type or reject the abstraction. Test this independently
of the special spelling of `?`.

## CLI: the error boundary is outside the loop

```text
import std.io.{stdin, write_line, Decoder, DecodeError, IoError}

enum Problem { Input(DecodeError), Output(IoError) }

fn longest(mut input: Decoder) -> Result[Text, DecodeError] {
    var line = Text.empty()
    var best = Text.empty()
    while input.read_line(mut line, limit: 65536)? {
        if line.starts_with("WARN ") and line.byte_len() > best.byte_len() {
            swap(mut best, mut line)
        }
    }
    Ok(take best)
}

fn main() -> Result[Unit, Problem] {
    var input = Decoder.new(stdin())
    let winner = longest(mut input).map_error(Problem.Input)?
    if not winner.is_empty() {
        write_line(winner).map_error(Problem.Output)?
    }
    Ok(())
}
```

`Decoder.new` takes the stream, with no initial allocation. `read_line`
replaces the destination and distinguishes EOF from an empty line. Its
`DecodeError` covers invalid UTF-8, the byte limit, growth refusal and
transport failure with the original `IoError`. Both buffers are bounded.
The first longest warning wins. The empty sentinel is valid only because
`WARN ` cannot match an empty line.

On a late read error both local buffers are destroyed. The decoder may have
consumed a partial record. No output call ran. On output failure a prefix
may already be visible; do not replay the line. The caller can distinguish
`Input(.Transport(.Closed))` from `Output(.Closed)` even though the leaf
error is identical. The labels occur once each, not inside every read.

## Library: a comparator that can refuse to rank

```text
// select
pub fn better[T, E](a: T, b: T, before: fn(T, T) -> Result[Bool, E])
    -> Result[view T, E] from a, b {
    if before(b, a)? { return Ok(view b) }
    Ok(view a)
}
```

```text
// routing
import select.better

pub struct Queue { name: Text, depth: Int? }
pub enum RankError { UnknownDepth }

fn less(x: Queue, y: Queue) -> Result[Bool, RankError] {
    let Some(dx) = x.depth else { return Err(.UnknownDepth) }
    let Some(dy) = y.depth else { return Err(.UnknownDepth) }
    Ok(dx < dy)
}

pub fn shorter(a: Queue, b: Queue) -> Result[view Queue, RankError] from a, b {
    better(a, b, less)
}
```

```text
// main
import routing.{Queue, RankError, shorter}
import std.io.{IoError, write_line}

enum Problem { Rank(RankError), Display(IoError) }

fn main() -> Result[Unit, Problem] {
    let a = Queue("east", Some(4))
    let b = Queue("west", Some(4))
    let selected = shorter(a, b).map_error(Problem.Rank)?
    write_line(selected.name).map_error(Problem.Display)?
    Ok(())
}
```

An infallible client now owes `|x, y| Ok(x.depth < y.depth)` for plain
integer depths **and** an error type if the context doesn't determine one.
An empty `Never` type can express impossibility but does not by itself
allow `Result[T, Never]?` inside a function returning another error type.
For now keep the infallible `better` from Design 2 and call this version
`try_better` if both are needed. This is a real cost: two variants could
multiply across `map`, `find`, `fold` and sorting. Do not count it as
solved by inference.

A tie prints `east`. An unknown depth returns `Rank` without displaying a
queue. The comparator runs once. If it also records a metric before failing,
that effect stands. Neither queue moves. A socket field still needs no clone. Replacing
`a` before the last read of `selected` must fail even after `map_error`.

## Service: fail between choosing and sending

Keep the [two-slot service](README.md#3-service-echo-one-path-per-connection)
and the generated `/missing` branch. Use a formatter that can write a page
into fallible storage. Both `format_page` and `audit.record` use `IoError`.
`audit.record` is mandatory: on failure close without a response. The audit
counts a **decision**, never delivery.

```text
// middleware
import std.http.{Request, Response}
import std.io.IoError
import audit

pub enum Failure[E] { Route(E), Record(IoError) }
pub type Handler[E] = fn(req: Request) -> Result[Response, E] from req

pub fn logged[E](request: Request, run: Handler[E])
    -> Result[Response, Failure[E]] from request {
    let reply = run(request).map_error(Failure.Route)?
    audit.record(reply.status).map_error(Failure.Record)?
    Ok(take reply)
}
```

```text
// main
import middleware.{logged, Failure}
import std.http.{Request, Response, OneShot, serve, ServeError}
import std.io.IoError
import pages.format_page

fn route(req: Request) -> Result[Response, IoError] from req {
    if req.path == "/missing" {
        let page = format_page(req.path)?
        return Ok(Response(404, .Owned(take page)))
    }
    Ok(Response(200, .Borrowed(req.path)))
}

fn handle(req: Request) -> Result[Response, Failure[IoError]] from req {
    logged(req, route)
}

fn main() -> Result[Unit, ServeError] {
    let policy = OneShot(slots: 2, head_bytes: 8192, timeout: 5.s)
    serve("127.0.0.1:8080", policy, 30.s, handle)
}
```

`serve` takes a handler for any reportable connection error. It reports a
handler failure, closes that connection and continues. It does not convert
it to a listener failure. `ServeError` covers listener and worker admission
failure after drain. A deadline cancels pending waits, not completed writes.

| Inject failure | Audit calls | Response writes | Cleanup and replay |
| --- | ---: | ---: | --- |
| Page creation returns `.Full` | 0 | 0 | `Route(.Full)`. Formatter releases incomplete storage. |
| Audit returns `.Full` after constructing an owned page | 1 | 0 | `Record(.Full)`. Destroy the page once. An audit prefix may exist. |
| Audit fails on a borrowed path | 1 | 0 | End the response's access, then reclaim request storage. No page to free. |
| Socket fails after sending a prefix | 1 | 1 attempted | Audit stands. Wait for I/O to stop using the response before cleanup. No automatic retry. |

A wrapper cannot claim `from request` while returning a view of its own
scratch. The `Err` path must not accidentally retain request data through
an unconstrained conversion. Here `E` is an independent, storable error.
A future design allowing an error to borrow an input needs to publish that
source too.

## What to keep, what to challenge

Keep the distinction between an error's type and its origin. Give identical
errors different labels at the first boundary where callers act differently.
Keep exact propagation and the ability to hold an outcome without running
the operation again. Those decisions do not depend on the final spelling.

The successful path now pays for `Ok`, `Result[Unit, E]` and explicit mapping.
The service signature nests two generic types before reaching `from`. The
comparison function risks duplicating a family of higher-order APIs. The
next test is to use **one** traversal with an infallible predicate, a
fallible predicate and an independently fallible producer. Compare a library
adapter against a language rule. Reject a shortcut if it hides which stage
failed, publishes a broader loan or demands a duplicate traversal protocol.
