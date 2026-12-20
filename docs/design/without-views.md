# Can we remove returned views?

Historical alternative to [returned views](candidate.md#which-loans-survive-a-call):
a function may use a caller's
storage during the call but cannot return access to it. Keep scoped callbacks,
exclusive mutation, owned results and typed failure. No reference counting
or implicit copying. Apply the [same jobs](booking-review.md#same-work-same-observations).

## 1. Read into the caller's buffer

The CLI doesn't need a callback or a returned line. Give the decoder a
reusable destination. `read_line` replaces its contents and returns `false`
only on EOF before a new line. An empty line is a successful read.

```text
var line = Text.empty()
var best = Text.empty()
while input.read_line(mut line, limit: 65536)? {
    if line.starts_with("WARN ") and line.byte_len() > best.byte_len() {
        swap(mut best, mut line)
    }
}
if not best.is_empty() { print(best)? }
```

The two owners exchange buffers. No copy of a winning line, no saved view,
no allocation required by `swap`. The next read must **replace**, not append
to, the old winner. Both owners are bounded by the line policy; neither may
reserve in proportion to the whole input. A failed read can leave `line`
changed. It cannot touch `best`, and `?` skips the output.

This is a credible alternative, not a free win. A decoder that can fill
caller storage directly fits. A decoder that can only offer its internal
scratch must copy **every** line into `line` or expose a scoped visit.
The [owned search](candidate.md#a-command-that-reports-the-longest-warning)
copies only new winners in that case. A decoder that can fill either
destination need not pay for a winner copy at all. Specify the source
before comparing byte counts.

## 2. Pass the winner to a consumer

A position tag can go stale after replacement. Avoid the tag and duplicate
nothing, even when `T` owns a socket. Keep the comparator call order and
forward selection through an imported wrapper.

```text
// select
pub fn with_better[T, E](a: T, b: T, before: scoped fn(T, T) -> Bool,
                         use: scoped fn(T) throws E) throws E {
    if before(b, a) { use(b)? } else { use(a)? }
}

// routing
import select.with_better
pub fn with_queue[E](a: Queue, b: Queue, use: scoped fn(Queue) throws E) throws E {
    with_better(a, b, |x, y| x.depth < y.depth, use)?
}

// client
with_queue(a, b, |q| print(q.name))?
```

One consumer works well. Now print **after** replacing `a`. The callback
cannot replace `a` while the selection call reads it. Let the callback
return an independent result instead: generalize both wrappers from `void`
to `R`, require an owning `R`, and return `q.name.clone()?`. The caller
can replace `a` after the call. The borrowed selector needs that same copy but changes
only the caller. Starting with this more general `R` avoids the second edit
at the cost of explaining it on day one.

The more revealing edit is to select from two independent pairs and pass
both winners to `compare_routes`. Without returned access the second call
nests inside the first. No data copy is necessary and no safety property
is lost. What moved is control flow and the obligation to forward each
consumer's error type through otherwise infallible selection code.

## 3. Keep the request, not a pointer into it

The [service](booking-review.md#3-service-echo-one-path-per-connection) adds a
`/missing` branch returning a generated 404 page. In both versions below,
`format_text` owns its result and can fail. An imported wrapper records the
chosen status exactly once **after** successful routing and **before** the
server writes. `note` is an infallible counter, not a claim of delivery.

The straightforward no-view route copies the path into a response. This
makes the server free to recycle parser storage before writing:

```text
fn route(request: Request) -> Response throws Error {
    if request.path == "/missing" {
        return Response.text(404, format_text("missing: {request.path}")?)
    }
    Response.text(200, Text.copy(request.path)?)
}
```

A stronger counterexample to the need for views is a **reply plan**:

```text
enum Plan { EchoPath, Page(Int, Text) }

fn route(request: Request) -> Plan throws Error {
    if request.path == "/missing" {
        return .Page(404, format_text("missing: {request.path}")?)
    }
    .EchoPath
}

fn logged(request: Request, route: scoped fn(Request) -> Plan throws Error)
    -> Plan throws Error {
    let plan = route(request)?
    note(plan.status())
    take plan
}
```

`EchoPath` contains no reference. The dispatcher still owns the request and
writes its path after `logged` returns. `Page` writes owned text. The plan
can be interpreted against the wrong request: `write(plan_a, request_b)`
is well typed. Keep interpretation private and immediately paired with the
original request. This works for a closed set of routes. An independently
written middleware that returns a slice of a decoded header must add a new
plan case, copy, or move the backing into the result. A range alone cannot
prove which backing or transformation it belongs to.

**Another viable design:** move an owned, immutable request into the handler
and return it inside the echo response with an offset. The pairing then
survives arbitrary forwarding. The parser must give up its buffer until the
response is released or obtain a replacement. A better wrapper cannot read
the consumed request after forwarding it. This is an attractive server design
when each connection already owns a detachable buffer, not a general way to
forward selections from two resources the caller must keep.

## What survives

Not one of the three original applications *requires* a general borrowed
return. The strongest case for it is the combination of independent library
wrappers and new clients: returning a selection directly keeps the caller's
control flow and errors out of the selecting library. The strongest case
against it is that even safe mixed results can prevent storage reuse on a
branch that owns everything. The [current proposal](candidate.md#when-can-the-caller-reuse-the-request)
publishes possible backing and tests when that prevents reuse.
