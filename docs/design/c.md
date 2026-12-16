# C · Explicit access

[Same three jobs](README.md). Let a signature describe exactly which
storage a result needs. In exchange, require the caller to respect that
dependency until the last use.

`read` lends shared access, `mut` lends exclusive access and `own` transfers
responsibility for cleanup. A `view T from a, b` may depend on either
source, so callers protect both. `scoped` callbacks cannot escape. Parameters
are checked against their declared access, including those of generic
functions. A `throws E` call returns a typed failure or a value. `?` exits
through lexical cleanup on failure, and `catch` maps errors explicitly.
The examples use the common `Error` family of their host library.

## CLI

```text
import std.io

fn main() throws Error {
    var input = io.stdin()
    var lines = io.lines(mut input, max_bytes: 65536)
    var best = Text.empty()
    while let Some(line) = lines.next()? {
        if line.starts_with("WARN ") and line.byte_len() > best.byte_len() {
            best.replace(line)?
        }
    }
    if not best.is_empty() { io.write_line(best.view())? }
}
```

`next(mut self) -> Str? from self throws Error` lends scratch until the
view's last use. `replace` copies the bytes into owned storage, reusing
capacity or failing before changing the value. No allocation for losing
lines is required. Storing a view in `best` instead conflicts with the next
`next` even if that read returns EOF. A decoder with the same borrowing
contract works without a new retention policy.

## Library

```text
// select
pub fn better[T](read a: T, read b: T,
                 before: scoped fn(read T, read T) -> Bool)
    -> view T from a, b {
    if before(b, a) { return view b }
    return view a
}
```

```text
// main
import select.better
import std.io

struct Queue { name: Text, depth: Int }

fn main() throws Error {
    let a = Queue("east", 4)
    let b = Queue("west", 4)
    let selected = better(a, b, |x, y| x.depth < y.depth)
    io.write_line(selected.name.view())?
}
```

This works with nonduplicable queues. Replacing `a` before printing must
fail, **even if `b` won**. A caller can print first or copy just the name.
A forwarding wrapper cannot promise `from b` alone. The view type matters:
merely adding `from` to an owned `T` would not make a second socket owner
valid.

## Service

```text
import std.{http, net, time, tasks}

fn echo(read request: http.Request) -> http.ResponseView from request {
    http.ok_view(request.path)
}

fn handle(own client: net.Lease, end: Instant) {
    let until = min(end, client.accepted_at + 5.s)
    http.one(mut client, echo, max_head: 8192, until: until) catch _ => return
}

fn main() throws Error {
    let end = time.now() + 30.s
    var listener = net.listen("127.0.0.1:8080", slots: 2)?
    scope group(until: end) {
        while let Some(client) = listener.accept(until: end)? {
            let started = group.start(own client, |own socket| handle(own socket, end))?
            if not started { break }
        }
    }
}
```

`accept` reserves before accepting. It returns absence on normal expiry,
including while waiting for capacity. A lease owns **both** connection and
reservation. Its destructor closes before releasing the slot. `start` takes
ownership even on refusal and destroys the rejected argument. It returns
`true` on admission and `false` if the scope expired first. The loop then
ends normally and the scope drains. Other admission errors
propagate after cancelling and draining siblings. This distinction is a
cost of exposing the admission loop; a plain unclassified spawn error is
not enough.

`http.one` parses one bounded request, calls `echo`, then writes while the
request is still live. Recycling scratch before the write finishes must fail
inside the library. No independent path allocation is needed, but a stalled
client can retain the parser buffer. The scope deadline cannot authorize
reuse while I/O still touches it. The [shared job](README.md#3-service-echo-one-path-per-connection)
requires cleanup even if the handler never runs.

**Pressure point:** how much of this machinery must an application actually
see? Offer the same managed server as A with a borrowing handler and compare
again. Otherwise the experiment confuses a language choice with a missing
library convenience.
