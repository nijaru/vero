# Callback edits · proposed answers

Try the [reader sheet](reader.md) first. These are predictions for the
[working candidate](candidate.md), not compiler results or reader feedback.

## Proposed answers

- **A: yes, 2. B: no.** Only `twice` grants its callback a mutable
  environment. The literal is fresh. Its body shows which local changes.
  A wrapper taking `mut step: fn(Str) -> Unit` writes `twice(mut step)`.
  The callee has to forward `mut` through any helper that needs that access.
  Neither declaration guarantees two calls by type. That is a library
  promise. Calling an otherwise legal comparison twice violates `better`'s
  contract even if no type error occurs.
- **C and D: no.** The first invocation cannot leave a capture missing on
  the second. A borrowed callable cannot be stored past return even if its
  current implementation happens not to capture anything. An API that
  retains work needs a distinct ownership contract. `mut` is not that
  contract.
- **E: no.** The callback promises no loan of `s`. It must work even if an
  implementation supplies temporary storage. The literal at this call site
  does not strengthen the imported contract.
- **F and G: reject under this draft.** F copies an existing view; G creates
  a new loan of a captured owner. Neither result has a published route back
  to the capture. This deliberately rejects a safe F. Accepting F by silently
  attaching every capture to every result would also keep unrelated data
  live and frustrate mutation. A generic identity taking a view by
  value is different: it has an explicit, tracked input to forward.
- **H: yes. I: no.** `Handler` promises the result can be kept by preserving
  this invocation's request alone. A saved fallback is not part of it.
  A response owning its fallback bytes is valid. `from(req)` is an upper
  bound, not a demand that every response must borrow.
- **J: yes. K: no.** `pass` takes a value; its existing dependency on
  `label` follows `saved`. In K the outer `from(line)` does not authorize
  the inner `fn(Str) -> R` to return its argument's storage. Check the
  closure return before checking the wrapper.

### Is rejecting F worth it?

Suppose a library normalizes a key into temporary storage. The caller wants
a borrowed status label that outlives the key. The tempting version captures
two existing views and returns one of them. The following two fragments
use pseudocode for equality and branching. Under this draft the first fails at
the closure return, even if both labels outlive the call.

```text
let yes = labels.primary.view()
let no = labels.fallback.view()
let result = relay(key, |s| if s == "ok" { yes } else { no })
```

For this binary decision, return a choice instead. The library learns
nothing about label storage and no text needs to be copied.

```text
let matched = relay(key, |s| s == "ok")
if matched { return labels.primary.view() }
labels.fallback.view()
```

For an open-ended lookup, an index can become stale. Instead publish the
context as an input. The callback can return a view of the label table but
not the temporary key. The wrapper preserves exactly that relationship:

```text
pub fn lookup[C](key: Str, table: C, pick: fn(t: C, s: Str) -> Str from(t))
    -> Str from(table) {
    pick(table, key)
}
```

In Rust, all three forms selected the same backing bytes on a hit and a
miss, even after the original input was cleared. A generic result could
carry the captured label. A handler required to lend from each request
could not return that same label. Rejecting F is therefore **not necessary
for memory safety**. It keeps the source visible without tracking hidden
callback dependencies. The cost is real: the explicit version needs a
different interface when the original library supplies only a generic relay.

**Decision for this candidate:** keep F rejected. Prefer returning a
decision for a closed choice and an explicit source for a borrowed lookup.
Reopen this if unmodifiable generic adapters repeatedly force copying or
duplicate an API just to convey backing. Any relaxation must preserve the
rejections of a temporary key, mutation of a still-borrowed label and
substitution of a capture for a request-only result.

## Maintenance checks

1. The next `read_line(mut input, mut line, ...)` conflicts with the
   saved view's later use. Naming the projection explicitly does not copy
   bytes. Move the winning buffer out of harm's way with `swap`, or copy
   into independent storage and handle failure before refilling.
2. A report queue that outlives the request cannot keep that error.
   Report before release, or enqueue just an independent error code if
   the path is unnecessary. If the path must survive, materialize owned
   bytes before release and handle allocation or queue refusal. Reporting
   failure does not make it safe to rerun the handler or write a reply.

3. **Not even immediate reporting is early enough.** The normalized
   buffer belongs to the handler, not the server. It dies before the
   server sees the error. Copying the success body changes nothing on
   this branch. Adding `from(req)` would name the wrong source. If the
   handler owns a separate normalized path buffer, finish reading the
   borrowed rejection and move that buffer into an owned error variant.
   This retains the allocation but needs no second path copy. A subrange
   would also need its bounds, or a copy of just that range. If the only
   available API lends bytes, do not assume it can transfer the buffer.
   No audit has run on this rejection.

The [reporting control](../comparisons.md#when-is-immediate-reporting-too-late)
separates a server-owned request from the handler's local storage.

## Selecting two winners

Both generic calls infer `T = view Queue`. Both leave the locals
readable. `better` lends a local descriptor, so its result can't escape.
`keep` takes copies and returns one. The original `shorter` reads the
queues themselves. The latter two results can escape but protect all
four queues until last use. Passing owners to `keep` requires `take`
and drops the loser before the caller resumes. See the [selection comparison](../comparisons.md#which-value-did-the-selector-borrow).

## Extracting a temporary

`?` supplies `Problem` from the enclosing return contract. A standalone
`let pending = read().map_error(Problem.Input)` has no such context, so the
constructor names its enum. Neither spelling chooses a stage automatically.

The direct chain consumes a fresh result. After extraction, write
`map_error(take step, Problem.Input)`. That moves the result, not a copy
of its text. If the helper lends the stored result instead, neither a dot
nor a `take` can transfer the referent. Consuming the view descriptor would
not supply the owned `Result` that `map_error` needs. Have the helper return
an owner or inspect the result without consuming it.

## Repairs for the three programs

These are replacements for the corresponding functions. Imports and the
unchanged selector and middleware are omitted. In the decoder, distinguish
failing to deliver a line from failing to keep it. The inner `Result` is a
named owner, not a temporary. This version deliberately returns stage labels
so the launcher can name all three failures.

```text
enum Problem { Input(ReadError), Storage(StorageError), Output(IoError) }

fn main() -> Result[Unit, Problem] {
    var input = decoder(stdin())
    var best = Text()
    while let Some(step) = with_next(mut input, |line| {
        if line.starts_with("WARN ") and line.byte_len() > best.byte_len() {
            return replace(mut best, line)
        }
        Ok(())
    }).map_error(.Input)? {
        map_error(take step, .Storage)?
    }
    if best.is_empty() { return Ok(()) }
    write_line(best).map_error(.Output)
}
```

For selection, copy just the name before replacing its possible owner. If
copying fails, the assignment never executes. The original tie prints `east`.

```text
fn main() {
    var a = Queue("east", 4)
    let b = Queue("west", 4)
    let name = text(shorter(a, b).name)?
    a = Queue("north", 1)
    write_line(name)?
}
```

For the service, pass `handle` to `local`. Returning `audited(echo(local))`
directly could lend `local` after destruction. Detach the body before the
local dies. A storage failure here occurs **after** a successful audit.

```text
enum Failure { Normalize(NormalizeError), Audit(AuditError), Storage(StorageError) }

fn handle(req: Request) -> Result[Response, Failure] {
    let local = normalize(req).map_error(.Normalize)?
    let reply = audited(echo(local)).map_error(.Audit)?
    Ok(respond(into_owned(take reply).map_error(.Storage)?))
}
```

`handle` no longer needs `from(req)`. Both the successful body and the
errors are independent. A callback allowed to borrow from its request may
return less than that allowance. `into_owned` returns an
[independent result](candidate.md#when-can-the-caller-reuse-the-request):
it can reuse an owned body or copy a borrowed one. The fresh success
goes directly to `respond`. Returning `audited(echo(local))` still fails
even with `from(req)`:
`local` is a different owner.

For the combined extraction, `let pending = normalize(req).map_error(.Normalize)`
lacks a destination enum. Use `Failure.Normalize` to store a mapped result,
or store the raw result and replace the first line of `handle` with:

`let pending = normalize(req)` followed by
`let local = map_error(take pending, .Normalize)?`.

`take` accounts for the named result. `?` supplies the error type from
`handle`. Neither changes who owns `local`, so neither removes the need to
detach the response. Inspection before transfer must not leave an outstanding
loan of `pending` at the move.

## Two failures, one error type

Here the library accepts a caller-supplied router and decides when to
invoke it. Unlike [auditing a reply](candidate.md#a-service-that-records-a-decision-before-writing),
this interface needs a callback. Both operations can fail with `IoError`.
The recorder still runs only after a successful route. It must succeed
before the server writes anything.

```text
pub enum Failure { Route(IoError), Record(IoError) }

pub fn logged(req: Request, run: fn(r: Request) -> Result[Response, IoError] from(r))
    -> Result[Response, Failure] from(req) {
    let reply = run(req).map_error(.Route)?
    record(reply.status).map_error(.Record)?
    Ok(take reply)
}
```

Even identical `IoError.Full` payloads leave different choices. After
`Route` the caller can select a fallback that still needs recording.
After `Record` it must withhold the response. Neither stage authorizes
replaying an uncertain write. Swapping the tags would type-check and be
wrong. Test the caller's decision, not just the error payload.

Extract the first operation into `let pending = run(req).map_error(Failure.Route)`.
Now there is no `?` or return context on that line. Qualify the constructor;
do not infer it by looking ahead to a later match. A pending success still
borrows from `req`. The [Swift control](../comparisons.md#can-the-stage-name-stand-alone)
tests this loss of context, not Vero's ownership rules.

## Extract the server policy

Keep the loopback test settings in one module and let applications supply their
own handler. The wrapper must preserve both promises: invocations may
overlap, and a borrowed response depends on its own request.

```text
// fixture
import std.http.{Request, Response, OneShot, serve, ServeError}

pub fn local[E: Diagnostic](run: shared fn(r: Request) -> Result[Response, E] from(r))
    -> Result[Unit, ServeError] {
    let policy = OneShot(slots: 2, head_bytes: 8192, timeout: 5.s)
    serve("127.0.0.1:8080", policy, 30.s, run)
}
```

Remove `Diagnostic` and the wrapper cannot pass an arbitrary `E` to
a server that reports it. No `Send` bound on `E` is needed: each worker
handles its own outcome before releasing the request. Moving error
reporting to a separate worker would change that contract.

Remove `shared` and the wrapper must fail at `serve`, even if today's only
caller passes a capture-free function. A plain callback can rely on its
calls not overlapping. Changing the slot count to one does not change the
imported signature. A serial server could instead accept a plain callback
and never dispatch concurrent invocations.

## Record every reply

A route used to call `audited` itself. Now a separate module adds a
fallback. Make recording mandatory for application responses on this
listener by wrapping the **one place** that hands a reply to the server.

```text
// gateway
import fixture.local
import middleware.audited
import std.http.{Request, Response, ServeError}

pub fn recorded(route: shared fn(r: Request) -> Response from(r))
    -> Result[Unit, ServeError] {
    local(|req| audited(route(req)))
}
```

```text
// main
import gateway.recorded
import std.http.{Request, Response}

fn route(req: Request) -> Response from(req) {
    if req.path == "/health" {
        return Response(200, .Borrowed(req.path))
    }
    Response(404, .Borrowed(req.path))
}

fn main() {
    recorded(route)?
}
```

The edit changes routing: both replies echo the path, but only the
health path succeeds. Neither branch imports the recorder or names
`AuditError`. A new early return still goes through the gateway. The
outer closure needs a shared route because requests may overlap.
`audited` is still a plain function. A moved response carries the
request loan through the gateway until the server finishes writing.

| Event | Required history |
| --- | --- |
| Health or fallback | Choose once, record 200 or 404 respectively, then attempt the write if still connected. |
| Recording fails | Withhold the reply. Don't manufacture an unaudited error page. |
| Write fails after recording | Keep the record. Don't route or record again. |

This is a library guarantee for this listener, not a type-level proof
that a process can't send other traffic. The route gets no socket or
write continuation. The server must not synthesize a response on a
handler error. Parser-generated replies, if any, would need a lower
hook. A route can still perform unrelated effects, including its own
logging. If the requirement is *exactly one durable record* across
retries, this interface alone cannot deliver it.

## Cache a setting behind a read

Now let the server choose its response status from configuration. It borrows
one configuration until `local` drains. The response still depends on the
request alone. `Share` is a checked promise about concurrent read access,
not a request for shared ownership.

```text
// settings
pub struct Config(code: Int): Share { code: Int = code }

pub fn status(config: Config) -> Int {
    config.code
}
```

```text
// application, using the local wrapper above
import fixture.local
import settings.{Config, status}
import middleware.audited
import std.http.{Response, ServeError}

fn run(config: Config) -> Result[Unit, ServeError] {
    local(|req| audited(Response(status(config), .Borrowed(req.path))))
}
```

Clients construct `Config(200)` and read through `status`. The fields are
private. The server callback needs `Share` for `Config`. Moving the status lookup
into a nested sequential helper must not hide the capture from the
server check. There is no reference count, lock or per-request copy
implied by the declaration.

- **Add a private unsynchronized lazy cache.** Reject the field in `settings`:
  **`Config` promises `Share`, but reading `cache` can mutate it without
  synchronization.** Compute the value at construction, keep a cache per
  request, or use a checked synchronized cell. Only the last option puts
  synchronization on the read path. None requires a caller edit.
- **Remove `: Share` instead.** That changes the public contract. Reject the
  capture at `local` even if the only field is still an integer. A serial
  caller may keep reading `Config`. Do not make a private field change an
  invisible edit to a public signature.
- **Read the setting once before serving.** Capture just the integer. Now
  the configuration needs no promise at all. Prefer this when one snapshot
  is correct for the whole run. It is not a substitute for live reload.

The [provider comparison](../comparisons.md#who-owns-the-sharing-promise)
checks these edits in separate compiled modules. The Vero examples
are still proposals.

## Does mutation need new syntax?

The CLI repair above reuses the winner's capacity. Compare it with
returning an independent replacement from a read-only callback:

```text
while let Some(step) = with_next(mut input, |line| {
    if line.starts_with("WARN ") and line.byte_len() > best.byte_len() {
        return text(line).map(Some)
    }
    Ok(None)
}).map_error(.Input)? {
    if let Some(next) = map_error(take step, .Storage)? {
        best = take next
    }
}
```

This read-only literal also works with the same exclusive visitor parameter.
It can need a fresh allocation
while the old winner still owns adequate capacity. Returning just a decision
is too late for a visit-only line. A third option needs no mutation of captured state:

```text
fn keep(mut best: Text, line: Str) -> Result[Unit, StorageError] {
    if line.starts_with("WARN ") and line.byte_len() > best.byte_len() {
        return replace(mut best, line)
    }
    Ok(())
}

while let Some(step) = with_next(mut input, mut best, keep).map_error(.Input)? {
    map_error(take step, .Storage)?
}
```

Here the alternative method takes `mut state: S` and `visit: fn(mut S, Str) -> R`.
The caller sees exactly which storage changes and the helper can reuse its
capacity. Every adapter now forwards state, even for a function that needs
none. Two unrelated mutable captures require grouping their access or a
second parameter. This version is compelling for a reusable accumulator,
less so as the only way to express a local update.

**Working choice:** reuse `mut` for callback access, not invocation count.
Prefer direct loops when possible. Keep the no-escape default. Reconsider
the conservative answer to F only with a concrete caller and a signature
that an independent reader can interpret.
