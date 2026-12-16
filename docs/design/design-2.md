# Design 2 · Choose what survives the call

Superseded for failure handling by [Design 3](design-3.md). This paper candidate uses the [three shared jobs](README.md). The
[no-view experiment](without-views.md) changed two decisions. Use ordinary
owned buffers for the CLI. Keep returned access for reusable selection and
handlers, but don't give every callback a separate capture mode. A function
parameter, including a function value, is borrowed for the call by default.

## Rules to read the programs

- Parameters read by default. `mut` grants exclusive access for a call.
  A mutating method requires a mutable receiver. `take` transfers a named
  owner. Fresh results can be consumed directly. Owners clean up on return
  and failure; transferring an owner ends responsibility at the source.
- A result without `from` cannot keep access to the caller's storage. A
  result `from a, b` may depend on either input. Protect both through its
  last use. `view T` refers to an existing `T`, never a second owner. A
  result can also contain a view inside a variant. `from` does not convert
  an owner into a view or silently copy anything.
- A callback cannot be saved or scheduled beyond the call under a normal
  parameter. Its **own** return contract says what it may lend. Forwarding a
  borrowed callback to another ordinary call needs no special marker.
- `throws E` names recoverable failure. `?` propagates it. In these programs
  the host library uses `Error` and `main` forwards its failures to the
  launcher. This does not settle arbitrary error conversion. Method calls
  on a view read the underlying value without taking ownership.

## CLI: change the destination, not the lifetime

```text
import std.io

fn main() throws {
    var input = io.stdin()
    var line = Text.empty()
    var best = Text.empty()
    while input.read_line(mut line, limit: 65536)? {
        if line.starts_with("WARN ") and line.byte_len() > best.byte_len() {
            swap(mut best, mut line)
        }
    }
    if not best.is_empty() { io.write_line(best)? }
}
```

`read_line` replaces the destination, checks the byte bound before growing
past it, validates UTF-8 and distinguishes an empty line from EOF. `swap`
exchanges the two owners without allocation. No string view or callback
appears in the client. A late decoding error skips output. On the sample,
`WARN café` wins and the equal-length `WARN abcde` does not displace it.

**Scratch-only decoder.** Keep the same output code. Replace `line` and the
loop with the following if copying every rejected line matters:

```text
while let Some(line) = decoder.next(limit: 65536)? {
    if line.starts_with("WARN ") and line.byte_len() > best.byte_len() {
        best.replace(line)?
    }
}
```

`next(mut self, limit: Int) -> Str? from self throws Error` lends a text
view. `replace` copies the selected bytes and can fail. Assigning the view
to a variable used after the next refill must fail. The two APIs expose
different storage capabilities. Do not require every reader to support both.

## Library: the comparison doesn't know about output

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
import std.io

fn main() throws {
    var a = Queue("east", 4)
    let b = Queue("west", 4)
    let selected = shorter(a, b)
    io.write_line(selected.name)?
}
```

Add a unique socket to `Queue` and supply it at construction. Neither
library changes. The callback borrows its two arguments, so comparing them
does not move a socket. Two selections compose directly:
`compare_routes(shorter(a, b), shorter(c, d))`. No wrapper has to know
whether `compare_routes` can fail.

**Rejected edit:** insert `a = Queue("north", 1)` before printing. A useful
diagnostic would say:

```text
Cannot replace a before the last read of selected.name.
shorter(a, b) can return access to a or b.
Print before replacement, or copy the name while both queues are live.
```

After the last read, replacement is legal. If the name must survive, save
`selected.name.clone()?` and print the saved owner. `shorter` cannot claim
`from b` alone, even if a particular caller always passes a shorter `b`.

## Service: one handler type, two kinds of body

The library's proposed response type and handler contract are:

```text
pub enum Body { Borrowed(Str), Owned(Text) }
pub struct Response { status: Int, body: Body }
pub type Handler = fn(req: Request) -> Response from req throws Error
```

`req` binds a fresh request on **each invocation**. `from req` applies to
that invocation's result, not to the handler object or some earlier request.
The server must keep the backing alive through the write or its cancellation
cleanup. A response with only owned data is legal under this upper bound.

```text
// middleware
import std.http.{Handler, Request, Response}
import metrics.note

pub fn logged(request: Request, run: Handler) -> Response from request throws Error {
    let response = run(request)?
    note(response.status)
    take response
}
```

```text
// main
import std.http
import std.fmt.format_text
import middleware.logged

fn route(req: http.Request) -> http.Response from req throws Error {
    if req.path == "/missing" {
        let body = format_text("missing: {req.path}")?
        return http.Response(404, .Owned(take body))
    }
    http.Response(200, .Borrowed(req.path))
}

fn handle(req: http.Request) -> http.Response from req throws Error {
    logged(req, route)?
}

fn main() throws {
    let policy = http.OneShot(slots: 2, head_bytes: 8192, timeout: 5.s)
    http.serve("127.0.0.1:8080", policy, 30.s, handle)?
}
```

`metrics.note` is an imported infallible status counter. A formatting error
returns before the counter changes. A failed write occurs **after** the
counter changes. Never retry merely because the client saw no response.
`take response` transfers the owned fields and the dependency together.
It cannot extend the life of borrowed bytes.

**Rejected edit:** return `.Borrowed(body.view())` for the generated page.
The local `body` dies on return. Point at the local owner, the escaping
field and the `.Owned(take body)` repair. Also reject a middleware that
stores the result in a global cache. Neither a type alias nor an indirect
call may erase the dependency.

`OneShot` still reserves before accepting, owns each slot through close,
releases a refused connection without waiting for a handler, interrupts
capacity waits on expiry, and drains before return. A response does not
own a socket. The [full operating conditions](README.md#3-service-echo-one-path-per-connection)
are unchanged except for the new `/missing` route.

## Cost of this choice

The public server can be simple, but the library must express a dependency
through an enum, a function type and a forwarding call. This is real type
system work. Design 2 deliberately protects the entire request through the
last use of the whole response, even on an owned 404. It does not promise
flow-sensitive release after matching a variant. A caller that must recycle
input earlier can consume the response into an independent owner, moving
owned text or explicitly copying borrowed bytes with a possible failure.

## Can we omit a single source?

Try reading these declarations without their bodies:

```text
fn route(req: Request) -> Response throws Error
fn cached(req: Request) -> Response throws Error
fn logged(req: Request, run: Handler) -> Response throws Error
```

Suppose `route` usually borrows the path but `cached` always returns
independent content. If one argument implies a loan, both results now keep
the request live. The caller cannot put even the independent result into a
long-lived cache without another annotation or a different return type. If
the body decides, changing a private implementation can invalidate clients.
If only a bare `view T` triggers elision, neither `Response` nor `Str?`
benefits and callers must learn which spellings count.

Now add `fallback: Str` to `route`. Returning its bytes also requires
`from req, fallback`. Binding that fallback in a closure does not make it
part of the request. Reject the closure as a `Handler` if it lends a capture:
the alias only permits dependence on the current request. Copying the
fallback into an owned body or changing the callback contract are different
repairs. In `logged`, guessing that only the parameter named `req` can
supply bytes would hide precisely this distinction.

**Keep published sources explicit for now.** Omitting them consistently means
independence from caller storage. This is a design prediction, not evidence
that readers will infer the rule. Next change the failures: give the decoder,
comparator and status recorder different error types. Test whether library
wrappers can distinguish origin without forcing application boilerplate.
