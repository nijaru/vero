# First synthesis: borrow for the call, choose what survives

**First draft.** See the [no-view experiment](without-views.md) and
[revised candidate](design-2.md). The [three jobs](README.md) exposed a choice that
syntax alone cannot settle. When a function returns something selected from
its inputs, should the result mean a position, a snapshot or access to the
original? All three can print `east` on the first run. Replace the queue
before printing and the programs disagree.

| Change | [A · Small core](a.md) | [B · Immutable values](b.md) | [C · Explicit access](c.md) |
| --- | --- | --- | --- |
| Replace the left queue after a tie | `Left` now reads the new queue | Still reads the original | Reject while the result is live |
| Add a unique socket field | Tag still works | No longer a `Value` | View still works |
| Refill a decoder's scratch | Fixed result buffer | Stabilize each exposed value | Copy only a winner |
| Return a path after parsing | Copy path into response | Retain immutable backing | Hold request through write |
| Expire while full | Server cancels the wait | Server cancels the wait | Accept loop and task scope must agree on expiry |

These are consequences of the proposed contracts, not measurements or
reader studies. In particular, comparing C's explicit accept loop with A's
server does not show that access checking requires more application code.

## Design 1

Try one default: a parameter lets the callee read during the call. A
function returning access beyond the call must name the backing in its
published interface. Returning an independent owner is different. The
caller pays for retention where it chooses to keep data. Assignment does
not silently freeze mutable storage or turn it into shared storage.

- `let` binds once. `var` allows mutation. `mut` lends exclusive access;
  `take` consumes a named owner. Owners clean up on ordinary exit. A
  short-lived callback borrows captures unless its interface says otherwise.
- `view T` reads an existing value. `Str` is a text view and `Text` owns
  bytes. A result's `from` clause lists possible backing inputs. A public
  wrapper must preserve that information. Do not infer a public dependency
  from a private body. Local inference can use a published dependency.
- `T?` means absence is possible. `throws E` means a call can fail. `?`
  on a call propagates failure. `main` alone accepts a union of the errors
  it explicitly propagates. Library boundaries name errors. No implicit
  exception or arbitrary conversion is required for the examples.
- Library operations can own concurrency policy. Expose lower-level tasks
  for custom scheduling only when a change makes their control necessary.
  The server must document its ownership interval even if no task appears
  in user code.

### CLI

```text
import std.io

fn main() throws {
    var input = io.stdin()
    var lines = input.lines(max_bytes: 65536)
    var best = Text.empty()
    while let Some(line) = lines.next()? {
        if line.starts_with("WARN ") and line.byte_len() > best.byte_len() {
            best.replace(line)?
        }
    }
    if not best.is_empty() { io.write_line(best.view())? }
}
```

`lines` borrows the input exclusively. `next` borrows the cursor exclusively
and returns a line backed by it. `replace` takes a read of that line, not
its storage. It may grow the destination, but needs no new capacity on a
hit that fits. The caller never stores an input view across `next`. Keep
this loop until a fallible iteration shorthand can distinguish a decoder
failure from a failed replacement just as clearly.

### Library

```text
// select
pub fn better[T](a: T, b: T, before: scoped fn(T, T) -> Bool)
    -> view T from a, b {
    if before(b, a) { return view b }
    view a
}
```

```text
// main
import select.better
import std.io

struct Queue { name: Text, depth: Int }

fn main() throws {
    let a = Queue("east", 4)
    let b = Queue("west", 4)
    let selected = better(a, b, |x, y| x.depth < y.depth)
    io.write_line(selected.name.view())?
}
```

Here is the entire repair for a caller that needs to replace the left
queue before output. Declare `a` as `var` and change the tail:

```text
let saved = selected.name.clone()?
a = Queue("north", 1)
io.write_line(saved.view())?
```

Only the name survives. A compiler should point to the later use of
`selected` if the copy is omitted, not demand that the queue become
copyable. This is a stronger test than counting tokens in the declaration.

### Service

```text
import std.http

fn echo(request: http.Request) -> http.ResponseView from request {
    http.ok_view(request.path)
}

fn main() throws {
    let policy = http.OneShot(slots: 2, head_bytes: 8192, timeout: 5.s)
    http.serve("127.0.0.1:8080", policy, 30.s, echo)?
}
```

One library contract makes this combination possible. For **each** request,
the server accepts a handler of shape `fn(request: Request) -> ResponseView from request` where `request` is that call's parameter. It must keep that
request alive through completion of the corresponding write. It may not
cache the result for a later connection. The server, not the handler, owns
capacity through close. The application need not spell a lifetime or spawn
a task to get those guarantees.

## Try to break this choice next

The synthesis favors C for returned access, A for service policy and B's
expression forms and local inference. It has not earned the complexity of
all three. Try these edits **before** adding a more powerful type system:

1. **Forward the handler.** Import a logging wrapper that runs after the
   handler and before the write. Give it only the handler signature. Can it
   return the same response without copying or writing a new kind of bound?
   Reject a wrapper returning a view of a local scratch string instead.
2. **Return a generated response.** Echo on one branch and format an owned
   error page on the other. If ordinary handlers now require separate server
   APIs or pervasive lifetime annotations, compare a response that owns its
   body with one that writes synchronously to a scoped sink. Keep delivery
   timing identical or state which requirement changed.
3. **Remove the access feature.** Implement `better` with a scoped consumer
   and `echo` with an owned response. If both edits stay clear and the copy
   is acceptable, a general returned-view mechanism has a weaker case.
   If a wrapper must materialize data or invert control at every layer,
   show the call sites where precision pays for itself.

The decision is not whether `from` looks attractive. It is whether a
library can hide the difficult part while callers retain the ability to
predict lifetime, failure and cost.
