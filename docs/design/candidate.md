# Design 10 · Reference programs and rules

This is a paper proposal. The [grammar](surface.lark) checks syntax,
not types or execution. Start with the [booking application](README.md#sell-two-groups-of-tickets)
or look up the rule you need below. The worked programs cover a
[command](#a-command-that-reports-the-longest-warning), a [generic library](#a-library-that-selects-without-copying)
and a [service](#a-service-that-records-a-decision-before-writing).

## Pocket reference

| Form | Meaning |
| --- | --- |
| `import timetable.{Trip, book}` | Bring public names into this file. Import the operations and types you use, not their private dependencies. |
| `lines(take input, limit: 0)` | [Choose by argument count](reader.md#which-declaration-runs), including a dot receiver. Labels and types check the chosen declaration; they don't select another one. |
| `let x`, `var x` | Bind once or allow mutation. Give an [empty initial state](live-frame.md) a type when needed: `var current: Frame? = None`. |
| `Desk(seats: 1)` | [Construct a value](construction.md) from public inputs. A separate input list hides the stored fields; `private` hides the field constructor too. |
| `f"{city}: {left} left"` | [Format](formatting.md) with borrowed text and copied integers. Use `write_line` to print or `text` for a [snapshot](README.md#text-and-output) that doesn't pin unrelated input. |
| `for x in items`, `for x in mut items` | Read each entry or lend it exclusively for one iteration. Neither form takes the collection. |
| `pub fn shorter(a: Queue, b: Queue) -> view Queue from(a, b)` | Publish the inputs, result and possible backing. Omit the result for `Unit`, not to infer public failures. |
| `x: T`, `mut x: T`, `take x: T` | Read, lend exclusive access, transfer ownership. Mark an exclusive or consuming argument when passing a named place. A receiver is the first argument, not an exception. |
| `stdin().lines()`, `lines(take input)` | A [dot call](#one-rule-for-the-first-argument) supplies the unmarked first argument. A fresh owner can move. A named place, including a field, needs an explicit marker to move or change. |
| `view T from(a, b)` | Read either input without becoming its owner. Keep both protected until the result's last use. `from` also bounds loans inside a returned container. |
| `mut rows: List[T] from(item)` | [The list](retention.md) may retain backing from the item on success or failure. Matching element types alone grant no such permission. |
| `Text`, `Str`, `text(name)?` | Owned text, a read of existing bytes, an independent snapshot. A `Str` parameter can read a `Text` without copying. |
| `if let Some(x) = value` | Inspect a named value or receive a payload from a fresh one. Nest patterns to select one case, as in `Err(Format(reason))`. |
| `match take outcome` | Consume a named enum and bind the active payload by value. Match fresh results directly. Handle every variant. |
| `Result[T, E]` | A value to return, store or match. `pending?` consumes it and forwards exactly `E` at the nearest result boundary; it never crosses a closure. `map_error` changes the error and forwards the successful value with existing dependencies. |
| `fn main()` | Direct `?` reports failure and exits after cleanup. Fall through for success unless [a problem was reported](statement.md). A typed `main` instead returns its declared result to the launcher. |
| `fn better[T](...)` | Write one algorithm for any `T`. Use only operations the signature promises. |
| `[S: LineSource]` | Require a [static promise](#when-a-generic-needs-a-trait) from the type, not a runtime interface object. |
| `fn(T) -> R` | Borrow a repeatable callable for this call. Its environment is read-only. `mut step: fn(T) -> R` instead grants exclusive access to that environment. Neither permits storing the callable after return or moving a capture out. |
| `shared fn(T) -> R` | Allow concurrent invocations during this call. All must finish before return. The environment must support concurrent access. |

### Read the three calls before opening a body

| Call | What the imported declarations settle | What still needs a library promise |
| --- | --- | --- |
| `max_by(stdin().lines(), byte_len, where: test)?` | The source moves. The optional winner owns its text. The test can't escape. | First on ties, one pass, growth and copy costs. |
| `shorter(a, b)` | Both queues stay readable but neither may be replaced through the last use of the view. | Which queue wins a tie. |
| `local(\|req\| audited(echo(req)))?` | Calls may overlap. Each reply may borrow only from its own request here. Handler errors and server errors have different destinations. | Whether a failed write retries the handler or a failed audit prevents output. |

The first question when editing any of them is what must survive.
Keeping a winner needs no extra code. Keeping a queue **name** rather
than access to the queue needs a snapshot. Keeping a **reply** beyond
the request needs a result type that rules out borrowed bytes. None of
these choices follows from how long the current implementation happens
to keep a buffer alive.

### Which loans survive a call?

Check each return boundary separately, including the return from a closure.
A result may keep borrowed storage through two routes:

- A `from` list names parameters that may back the result. For a callback
  those names belong to that invocation, not its environment.
- A `take` parameter can pass on dependencies already carried by the
  transferred value. No repeated source annotation is needed for a
  return. This applies to concrete and generic types. Without inspecting
  the body, preserve possible incoming loans in either result arm that
  can carry them. This doesn't permit storing the value in another
  argument: a surviving writable destination still needs `from(item)`.

A capture is neither route. The rule applies to existing views as well as
new loans, including views nested in errors. A generic caller cannot repair
an invalid callback return. This restriction costs expressivity; it does
not mean the backing always dies at return. See the [fallback lookup](callback-edits.md#is-rejecting-f-worth-it)
for two ways to keep the result without copying its bytes.

### When is an owner free to change?

Follow the value that still needs the owner. A call can leave more
than one such value. Check these in order:

1. **What crossed the boundary?** Use the declared sources, incoming
   dependencies of transfers and [payload types](#what-crosses-a-private-boundary).
   Include writes to surviving destinations on both success and failure.
2. **What can still be used on this path?** A [returned line](lines.md#when-can-the-filter-read-again)
   leaves the loop; a discarded miss doesn't. A pending result can
   carry either arm. After a consuming match, follow the selected
   payload, not the discarded alternative. Include reads during cleanup.
3. **What did replacement actually end?** Follow the storage, not the
   spelling of the argument. An [earlier reference](retention.md#when-does-the-statement-release-the-timetable)
   sees new dependencies written through it. Replacing a list ends its
   old contents, not a city view already saved elsewhere. A call with
   permission to modify the list isn't proof of replacement.

Allow mutation when no remaining access conflicts. Neither `Err`, a
dropped result nor the end of a helper is a general release point.
Work registered beyond a call adds a [separate obligation through drain](registration.md#two-independent-promises).

### When can the caller reuse the request?

The [server](#a-service-that-records-a-decision-before-writing) can write
a reply immediately or save it for later. The difference should be
visible in the imported result type, not inferred from the helper's name.

| Call | Can the caller release the request while keeping the result? |
| --- | --- |
| `audited(echo(req))` | No. The response may still read the path. Taking the reply doesn't copy its body. |
| `into_owned(take reply)` | Yes, if this was the last loan. Both `OwnedResponse` and `StorageError` are independent. |
| `respond(take owned)` | Yes. Wrapping independent bytes in a general response introduces no source. |
| A conversion that returns the original reply on refusal | Not until the caller has ruled out refusal or finished with its payload. |

**Keep a specific result type when it buys earlier reuse.** If
`into_owned` took a response and returned another `Response`, the
caller would have to preserve the possible loan even if today's body
always copied. A read-only snapshot with no return sources could also
promise independence, but couldn't move an already owned body out of
the argument. [The normalized handler](callback-edits.md#repairs-for-the-three-programs)
needs both guarantees.

### What crosses a private boundary?

**Export which loans a type can carry. Don't export its fields.** The
defining module derives the same fact for private and public storage.
A caller needs two answers: can the value carry a loan of its own, and
which type arguments can pass their loans through it? These are
interface facts, not new source annotations or runtime tags.

| Imported type | Can a value depend on external storage? |
| --- | --- |
| `Text`, `OwnedResponse`, `StorageError`, [saved `Row`](statement.md#hide-the-saved-row-without-hiding-its-loans) | No. They can still lend their own storage to a reader. |
| `Str`, `Response` | Yes, even with no type arguments. A particular value can be independent. |
| A private `Stored[T]` containing a `T` | Only through `T`. Wrapping a reply doesn't detach it. Wrapping a saved row doesn't borrow the timetable. |
| `Result[T, E]` | Through `T` on success and `E` on failure. Keep both possibilities until the caller rules one out. |

Combine the possibilities of stored fields and variants, substituting
the summaries of nested types. Keep the alternatives for a public enum
that the client can match. For private alternatives, expose only their
union. An unknown representation must allow loans, including through
its arguments. Never infer independence from a type name or the current
constructor body. Independence says nothing about copying or concurrent
access.

For a retryable conversion, changing only the error from
`StorageError` to `Stored[Response]` is enough to block immediate reuse.
After a consuming match, the independent success releases the request;
a refusal saved for later still holds it. A wrapper cannot erase that
difference by hiding its payload.

The type limits **what can carry** a loan. The call limits **where it
can come from**. A read parameter still needs `from` to back a return.
A taken parameter can already carry loans. For example, change a private
`OwnedResponse` field from `Text` to a body that can borrow. Even if
`into_owned(take reply)` still always copies, its unchanged signature
now permits forwarding the request dependency. The exported fact
changed: recheck clients, including through `Stored[OwnedResponse]`.
At a premature reset, show **reply may still read this request** and the
later use, not the name of a private field. Restore an independent
result type to keep the old guarantee.

This is a public interface change, not necessarily an invalid definition.
An interface comparison must flag lost independence even when no client
is present. A clean build without an earlier interface can't infer the
author's old intent. In contrast, [returning a new loan without a source](statement.md#hide-the-saved-row-without-hiding-its-loans)
is invalid in the provider even on a clean build. The [separate-crate
controls](../comparisons.md#when-is-immediate-reporting-too-late) test the
distinction with explicit Rust lifetimes, not inferred Vero summaries.

## A command that reports the longest warning

```text
import query.max_by
import std.io.{stdin, write_line}
import std.text.byte_len

fn main() {
    let best = max_by(stdin().lines(), byte_len, where: |line| line.starts_with("WARN "))?

    if let Some(line) = best {
        write_line(line)?
    }
}
```

Read every line. Among warnings, keep the first with the greatest byte
length. Print nothing if none matched. A later input error still prevents
all output. `if let` reads the present value without taking it out of
`best`. Even an empty winning line is distinct from no winner.

`?` means stop here on failure. [The same call without the marker](direct.md#change-one-caller)
can instead supply a result to inspect here. At the program entry point, the default
is to report the error on stderr, clean up and exit unsuccessfully. Reaching
the end succeeds unless the command explicitly reported a failure. No error enum or `Ok(())` is needed just to do that.
Leaving off `?` does **not** ignore an error or propagate it silently.
`write_line(line)` alone leaves an unhandled result and is rejected.

For the longest line regardless of prefix, use
`max_by(stdin().lines(), byte_len)?`. Leave out `where:` rather than
supplying a predicate that always returns true.

`lines()` takes the input. It grows storage as needed for a record, not
for the whole stream. A single long line can still exhaust memory. `max_by` consumes
that source in one pass and returns `Result[Text?, ReadError]`. The caller
gets an independent winner. No list of lines, retained input stream or
borrow of a decoder survives the scan. The predicate sees each validated
line once. Only matches reach the key function, once each. Ties keep the
earlier line. The reader can reuse its line buffer and the query can
reuse one winner buffer and a score. Either buffer can fail to grow.
The [generic query](lines.md#what-the-constraint-doesnt-buy) must be
prepared to copy every improvement: a borrowed line isn't permission
to take its storage. The explicit loop below can swap instead.

For a source with a record budget, change only the source to
`stdin().lines(limit: 65536)`. This is the [bounded comparison](README.md#1-cli-retain-the-longest-warning),
not a default cutoff. It rejects oversized lines even when they would
not match. Use it when a producer must not dictate memory use.

Why not `filter(...).max_by(...)`? A lazy filter would have to keep its
predicate after `filter` returned. The [borrowed callback](#pocket-reference)
contract does not allow that. A `where:` argument is an ordinary named
argument. Both callbacks finish during `max_by`. There is no new query
syntax or special compiler fusion. This API handles a read-only test and
an integer key. For a [prefix supplied by the caller](lines.md#keep-a-prefix-for-later),
store the setting if the scan must use today's value. Delaying the call
instead reads whatever value is current then. The [reference run](../comparisons.md#bound-a-line-on-an-open-pipe)
also ranks by a trailing digit to check that this is not a longest-line
primitive in disguise.

### When the caller wants the buffers

Use the same input contract directly to supply reusable storage or make
additional decisions on each line. This version exploits one fact about
this predicate: an empty line cannot win. It is not a general substitute
for an optional result.

```text
import std.io.{stdin, read_line, write_line}

fn main() {
    var input = stdin()
    var line = Text()
    var best = Text()

    while read_line(mut input, mut line)? {
        if line.starts_with("WARN ") and line.byte_len() > best.byte_len() {
            swap(mut best, mut line)
        }
    }

    if not best.is_empty() { write_line(best)? }
}
```

`line.starts_with(...)` reads `Text` through the [standard `Str` parameter](reader.md#interfaces-for-the-edits).
It borrows the bytes exactly as `line.view().starts_with(...)` would.
The boolean keeps no loan, so `swap` can immediately use both buffers.
Only this read projection is implicit here. A generic `T` does not change
from an owner to a view just because a function reads it.

`read_line` replaces the destination with one validated UTF-8 line. Only LF
is a delimiter. CR counts as data, including immediately before LF. An empty
line succeeds; EOF before another line returns `false`. A final line needs
no LF. Choosing reusable storage imposes no length limit.

For the bounded version use `read_line(mut input, mut line, limit: 65536)?`.
Count bytes, not characters or buffer capacity. After exactly 65,536 bytes,
LF or EOF completes a valid record. Once the
reader has another non-LF byte it must report an input error without waiting
for a full buffer, the end of the line or EOF. It must not grow storage in
proportion to an oversized record. A sender can leave the pipe open forever:
bounded memory alone does not guarantee that the command reports the error.
This says nothing about the raw stream offset after buffering or failure.

A failed read may change `line`, but cannot touch `best`. `swap` exchanges
two `Text` owners in constant time without allocation or failure. Capacity
travels with the contents. A winner's external buffer stays in place; a
bounded inline representation may move with its owner. This is a contract
of `Text`, not a promise that swapping arbitrary inline arrays is cheap.
[Goose's two-slot alternative](../comparisons.md#two-growing-buffers-without-a-heap-allocator)
avoids swapping the values at all. Equal lengths keep the first match.
Empty text cannot be a warning. `write_line` checks the final flush. Failure
may leave partial output and never triggers automatic replay. For several
writes, [check completion once](owners.md#what-if-the-last-write-fails)
without flushing on an early error.

### When the caller needs to recover

Changing buffer policy did not change error handling. Now make a different
edit: expose the command as a library operation. A caller needs to know
whether output might already have started. Keep the high-level scan.

```text
import query.max_by
import std.io.{Stdin, lines, write_line, ReadError, IoError}
import std.text.byte_len

pub enum Problem { Input(ReadError), Output(IoError) }

pub fn report(take input: Stdin) -> Result[Unit, Problem] {
    let best = max_by(lines(take input), byte_len, where: |line| line.starts_with("WARN "))
        .map_error(.Input)?

    if let Some(line) = best {
        return write_line(line).map_error(.Output)
    }
    Ok(())
}
```

`Input` guarantees no output was attempted. `Output` does not. A caller
can now store the outcome or match those cases. The default command does
neither. It reports each operation's own diagnostic, not an inferred stage
or a stable machine-readable label. If the label matters, use `report`.
A thin command can call `report(stdin())?` without repeating its enum.

Only the designated entry point gets this default. Omitting a result on
an ordinary function means `Unit`, not an inferred set of errors. A `?`
inside a closure cannot escape to `main`. The entry point is not a helper
other code can call to terminate the process. Its direct `?` sites each
need a reportable error, not a common type. Report while borrowed details
are live, then unwind ordinary scopes once in reverse order. A diagnostic
write failure still means failure; do not recursively report it or retry
the original operation. An explicit `main() -> Result[Unit, E]` keeps
ordinary exact propagation and reports only the returned error.

## A library that selects without copying

```text
// select
pub fn better[T](a: T, b: T, before: fn(T, T) -> Bool) -> view T from(a, b) {
    if before(b, a) { return b }
    a
}
```

```text
// routing
import select.better

pub struct Queue { name: Text, depth: Int }

pub fn shorter(a: Queue, b: Queue) -> view Queue from(a, b) {
    better(a, b, |x, y| x.depth < y.depth)
}
```

```text
// main
import routing.{Queue, shorter}
import std.io.write_line

fn main() {
    let a = Queue("east", 4)
    let b = Queue("west", 4)
    let selected = shorter(a, b)
    write_line(selected.name)?
}
```

`Queue` uses field order. Literal `Text` starts with static bytes. `better` tests
right against left once. A tie prints `east`. Adding a socket to each queue
changes construction, not selection. Neither owner moves.

**Removed:** `return view b` and the matching `view a`. At a return site
whose declared result is `view T`, a readable place of type `T` supplies the
view. An existing view forwards unchanged. There is no general conversion
from a temporary to a view. Changing the return type to owned `T` must not
silently move or clone a borrowed noncopyable queue. The two declared
sources still matter: `shorter` cannot promise only `from(b)`.

### What did the caller keep?

A view preserves access to the **selected value**, not a slot to look up
again later. While `selected` is live, neither possible source may be
replaced, moved or closed by consuming it. This remains true if the caller
can tell from the depths that the right queue won. A comparison is not a
proof that narrows the public source list.

Now add a routing key. With `choose(key: Str, a: Queue, b: Queue) -> view
Queue from(a, b)`, the caller may refill the separate key buffer as soon
as the call returns, before reading the winner. If the candidates are
disjoint fields, an unrelated counter remains writable. Passing a key that
aliases a protected field does not exempt that field. The call cannot
defer a final read of the key until the view dies. This is where naming
sources buys more than a [suspended projection](../comparisons.md#does-a-lookup-keep-its-key).

**Print the original name after replacement.** If the snapshot fails,
neither queue has changed. Keeping `selected` and reading `selected.name`
after the assignment instead must fail at the assignment, even when
today's winner is `b`.

```text
import routing.{Queue, shorter}
import std.io.write_line
import std.text.text

fn main() {
    var a = Queue("east", 4)
    let b = Queue("west", 4)
    let saved = text(shorter(a, b).name)?
    a = Queue("north", 2)
    write_line(saved)?
}
```

- **Use the original endpoint after changing the active queue:** keep the
  original owner live. Redirect a separate binding to another queue instead
  of overwriting the owner. A saved name cannot keep an endpoint open.
- **Recover after a failed comparison:** an unexamined `Result[view Queue,
  RankError] from(a, b)` may still carry a winner. Once a consuming match
  selects `Err` with an independent `RankError`, neither queue is held by
  the discarded success alternative. An error carrying a view must still
  protect its own backing. Failure alone does not release a loan.

These are [cross-module checks](../comparisons.md#select-a-value-or-its-slot),
not promises that reading a queue freezes its external state.

## A service that records a decision before writing

```text
// middleware
import std.http.Response
import std.audit.{record, AuditError}

pub fn audited(take reply: Response) -> Result[Response, AuditError] {
    record(reply.status)?
    Ok(take reply)
}
```

```text
// main
import middleware.audited
import std.http.{Request, Response}
import fixture.local

fn echo(req: Request) -> Response from(req) {
    Response(200, .Borrowed(req.path))
}

fn main() {
    local(|req| audited(echo(req)))?
}
```

[`local`](callback-edits.md#extract-the-server-policy) is the application's
loopback test fixture. It sets the address, admission limits and deadlines
once, then calls `serve`. It isn't a production server default.

`serve` expects a handler returning `Result[Response, E]` backed at most by
that invocation's request. The [imported fixture](callback-edits.md#extract-the-server-policy)
publishes the same requirement:

```text
fn local[E](run: shared fn(r: Request) -> Result[Response, E] from(r))
    -> Result[Unit, ServeError]
```

Here `E` is `AuditError`. The outer `?` sees only `ServeError`, not
an audit failure from one connection. Changing a sequential fixture to
this signature forces a check of the captures at the call, even if the
test happens to send only one request. The inline callback is checked
against that contract. It needs no named forwarding function or repeated `AuditError`
import. Extracting it into a public function requires publishing the result
and its source again.

The recorder needs a status, not permission to run a handler. Taking
the finished reply removes the inner callback and the middleware's
dependency on `Request`. An owned body moves through unchanged. For a
borrowed body, moving the reply preserves the loan that `echo` already
made. No second `from` is needed. The distinction is visible even across
modules: `echo` borrows a path from a request; `audited` receives a
response by value and cannot lend its own local storage.
If the caller saves the reply first, write `audited(take reply)`.

The path is the raw bytes before the query. A response body borrows bytes
or owns them. The server keeps the request alive through writing **after**
the handler returns. An audit failure drops the reply before any write.
A failed write doesn't undo the audit. Both failures are connection-local.
The same `from(r)` covers a handler error that borrows request bytes.
The server finishes reporting or discarding it before releasing the
request, even on expiry. It cannot enqueue borrowed bytes for later or
return them in `ServeError`. This restricts lifetime, not how long the
server should wait for a stalled reporter.
For one request, the application calls `echo` once and `audited` attempts
one record. The recorder gets a status, not a continuation or a socket.
A different route could omit `audited`: this is a choice at the call
site. To cover every route, [put recording at the server boundary](callback-edits.md#record-every-reply).
Only the server starts the response, at most once. This is a library promise, not a
consequence of `Result`. See the [double-resume comparison](../comparisons.md#can-one-audit-lead-to-two-writes).
A client can see no response even when the audit succeeded: the connection
can expire between recording and writing. The server must not call the
handler again to repair a partial write.

The [service exercise](README.md#3-service-echo-one-path-per-connection)
tests overload and shutdown. That's why this server specifies two slots,
a request bound, a timeout and a run duration. These are not proposed
defaults for an HTTP server.
Reserve before accepting. The acceptor owns the socket and slot until a
worker takes both. On dispatch refusal the acceptor closes the socket itself.
Only local close releases capacity, not handler return or the last write.
The five seconds start at acceptance, not dispatch. Recording does not
restart the clock. The earlier server deadline interrupts capacity waits
and I/O. Stop admission before draining: a slot released during shutdown
must not admit a queued client. Expiry is normal; listener or admission
failure reaches `main` after drain. See the [loopback comparison](../comparisons.md#count-accepted-connections-through-close).
### Which calls may overlap?

The server takes `run: shared fn(r: Request) -> Result[Response, E] from(r)`.
Here `shared` permits overlapping invocations during the call, not retention
after return. The server drains even on failure. Ordinary `fn` makes no
promise of concurrent safety. A wrapper that takes plain `fn` and forwards
it to `serve` must fail at the forwarding call: **the server may invoke
`run` concurrently; require `shared fn` on the wrapper**. The reverse is
fine: a sequential helper can use a shared callback. See the [extracted
wrapper](callback-edits.md#extract-the-server-policy).

The example captures nothing. For shared mutable inventory, see the
[booking service](booking-service.md#put-the-socket-outside-the-decision).
Now capture a read-only configuration.
Lending it until drain is enough if the reachable data permits simultaneous
reads. A private unsynchronized cache updated on a read breaks that promise.
Reject the capture unless the cache is isolated per request or synchronized.
Check the promise at the defining module as well as the use: a private
representation change cannot silently make a shared callback unsafe.
An exclusive `mut` callback cannot also be shared.

**Who proves a capture safe?** Infer concurrent-read safety for local
aggregates and closures from every reachable field and capture, including
those used by nested closures. Stop at an imported nominal type: rely on
its published `Share` promise, never its private layout. A public type
such as `pub struct Config: Share { code: Int }` must satisfy the check
in its defining module. Check all variants, not just the current one.
Generic code must require the promise for any unknown type it shares.
Skipping the promise keeps the type usable sequentially. The same declaration position works
on an enum. For example, `pub enum Failure: Send` must permit exclusive
handoff of every payload, even when the current caller expects only a
scalar error.

`Share` permits concurrent reads while the owner stays live. It does not
authorize moving the owner to another worker, keeping a loan after drain,
or mutating the owner through an ordinary alias. Synchronized primitives
must establish safety at their own boundary. The marker says nothing
about contention or whether two reads return the same value. See the
[private cache edit](callback-edits.md#cache-a-setting-behind-a-read).

This is a property of the callable, not a blanket permission to send every
argument across workers. It neither transfers ownership nor requires heap
allocation. The [Pony comparison](../comparisons.md#can-two-workers-read-the-same-batch)
explains why read-only access alone is insufficient.

For [two joined workers](compute.md#when-refusal-matters-charge-and-record-an-attempt)
or [a dynamically growing work group](tasks.md),
distinguish the ability to hand an exclusive input to another worker
(`Send`) from sharing the callback's environment (`Share`). Both loans
last through drain, including when the second admission fails.

## When failure returns the input

The [print spooler](spool.md) tests a transfer across modules. Only a full
queue gives the caller its batch back. An acknowledgement failure cannot
authorize fallback, even if it has the same error type as a local write.

## What moves when the winner is a view?

The routing application now compares the winners of two pairs. Each first
round returns a view. The final round needs one of those values, not access
to the local variables holding them. The distinction changes which helper
we want. Here is the second helper alongside `better` in `select`:

```text
pub fn keep[T](take a: T, take b: T, before: fn(T, T) -> Bool) -> T {
    if before(b, a) { return take b }
    take a
}
```

```text
// routing, with Queue and shorter as above
import select.keep

pub fn finalist(a: Queue, b: Queue, c: Queue, d: Queue)
    -> view Queue from(a, b, c, d) {
    keep(shorter(a, b), shorter(c, d), |x, y| x.depth < y.depth)
}
```

Replace `shorter(a, b)` in the original caller with `finalist(a, b, c, d)`
for two additional live queues. Four equal depths still print `east`.
There are three comparisons, no queue copies and no closes during selection.
Both results are fresh. If you name them `left` and `right` to inspect
them first, pass `keep(take left, take right, |x, y| x.depth < y.depth)`.
Either way, the caller protects all four possible queues until last use.
The local bindings need not survive.

- `keep` transfers whichever `T` wins and drops the loser. For `T = view
  Queue`, dropping the loser drops a descriptor, not a queue. With actual
  queue owners the same code would dispose of the losing queue. That is
  why we cannot replace the original borrowed `better` with `keep`.
- `better` instantiated at that same view type would instead lend access
  to a **descriptor**. Returning that outer view would outlive its local
  source. Do not silently flatten it or specialize the generic contract.
  If a caller needs a descriptor by value, pass that value through `keep`.
  See the [separate-crate control](../comparisons.md#which-value-did-the-selector-borrow).

`take` always transfers the named value as it stands. It grants no extra
rights over storage reached through that value. `return take b`, a final
`take a`, `save(take back)` and `match take outcome` use the same rule.
There is no separate ownership mode for matching. A `mut` loan instead
leaves the caller a usable value when the loan ends. It cannot substitute
for a transfer that may destroy the loser.

`view` answers **what did I get?** `from` answers **what must stay live?**
Removing `view` would conflate access to a queue with a returned value
containing a loan, such as `Response from(req)`. Removing `from` would
leave the caller guessing whether the routing key must also stay live.
Keep both distinctions, without an extra rule for views passed by value.

## Inspect first, propagate once

In the [dashboard](lines.md#what-the-viewer-writes), `if let Err(Format(reason)) = scan`
reads through both variants without consuming the result. Each constructor
must belong to the type at that depth. A miss leaves the value intact.
A binding reads the payload; saving a copyable offset is fine, moving
an owned message through that binding isn't. Use `match take scan` for
exhaustive recovery by value.

`scan?` consumes the result on **both** paths. It yields the success
payload or returns the original error. This is an operator, not an
unmarked argument to a consuming function. A borrowed result or a field
behind a read receiver isn't available to consume. Neither path erases
payload loans or permits an error to escape an undeclared source.
`show(pending?)` can therefore display an owned snapshot without copying
its table. Moving the question mark to the earlier build call would
skip displaying the previous report on failure.

## Name the stage, not the enum twice

`report` already names `Problem`. In `max_by(...).map_error(.Input)?`,
`?` requires exactly that error type. The signature of `map_error` therefore
expects a converter `fn(take ReadError) -> Problem`. In this position
`.Input` means the constructor `Problem.Input`. The final `write_line`
gets the same context from the declared return type, without a `?`.

This is a rule for **constructor references**, not a special case for
errors. When the expected callable returns a known enum, look up a leading
`.Case` in that enum and check the constructor against the entire callable
signature. Do not search imports, guess from the payload type, or use later
statements to infer an earlier binding. With no destination yet, write
`let pending = read().map_error(Problem.Input)`. The result can now be
stored, matched or returned without running `read` again.

Why keep `map_error`? A shorter `read()?Input` would combine conversion
and early return. It would need a second form for storing the outcome or
returning it directly. Inferring the stage from `ReadError` would fail as
soon as [two operations report the same error](callback-edits.md#two-failures-one-error-type).
Keep one consuming operation that works in all three positions. Its success
path forwards the value and any existing loans. Only failure calls the
converter, once. `?` alone never converts.

## One rule for the first argument

Design 7 wrote `input.read_line(mut line, ...)`. Both the stream position
and the buffer change, but only the second argument showed it. A consuming
receiver needed its own spelling, `(take step).map_error(tag)`.

In Design 8, **a dot call supplies an unmarked first argument**. Check it
like any other argument. A named place passed unmarked grants read access.
For exclusive access or transfer, put the place inside the argument list:
`read_line(mut input, mut line, ...)` or `map_error(take step, tag)`.
Both call forms use the same operation and signature. The declaration's
`self` is an ordinary first parameter. Changing a library operation from
read to exclusive cannot silently grant it more access at a dot call.

For dot lookup, a public operation declared with `self` in the type's defining
module is available through the receiver. Importing `Trip` suffices for
`trip.fits(group)`. Calling `fits(trip, group)` by name requires that name
in scope. Likewise `stdin().lines()` needs no separate import of `lines`,
but `lines(take input)` does. Don't search unrelated modules or let an
incidental import redirect a dot call. The standard read projection from
`Text` to `Str` still supplies string operations. A conflict needs an
explicit ordinary call.

A closure literal is fresh too. In `twice(|s| { count += 1 })`, the
parameter of `twice` must allow a mutable environment and the body must
have exclusive access to `count`. Naming that closure changes the call to
`twice(mut step)`. The binding can be used again after the call. This is
the same rule as for any other argument, not a second closure syntax.

The distinction is between a place and a fresh value, not a short and a
long expression. `job.input` is still a place. `shorter(a, b).name` is
reached through a view, not a fresh owner. Calling `text(shorter(a, b).name)` reads
it. The resulting `Result` is fresh, so `.map_error(tag)` can consume it.
Binding that result to `step` introduces a name the caller could use again;
now the transfer must be visible. The [spooler](spool.md) makes the same
distinction between matching a fresh submission and `match take outcome`.

The cost is an extra `mut` in the ordinary line loop. Inferring all receiver
modes would keep the chain short but hide which call invalidates a name.
Requiring ordinary calls for every operation would also lose useful chains
on fresh results. Keep those chains, not a separate receiver access rule.
This describes access to the argument, not purity: a read can perform I/O
or use a synchronized cache.

## When a generic needs a trait

**Pass a function for a choice at this call. Name a trait for a promise
the type makes across calls.** The [queue selector](#a-library-that-selects-without-copying) can
choose a different ordering on each invocation. It shouldn't require a
queue to declare its one true ordering. In contrast, the [report and
query](lines.md) both need to advance the same kind of reader, and the
[tenant counter](names.md#an-external-naming-rule-for-tenant-reports)
must keep one naming rule for the life of the table.

| Caller writes | Who supplies the behavior? |
| --- | --- |
| `better(a, b, shorter)` | The caller lends a comparison for this call. |
| `accumulate(mut log, mut counts)?` | The type of `log` provides the required read operation. |
| `Services(take policy)` | The table owns this policy value. Its type supplies the operation. |
| `Filtered(take input, Short(prefix.view(), 7))` | The [filter](lines.md#what-if-the-caller-supplies-the-test) owns the rule, but the rule still borrows the prefix. |

### One declaration and lookup rule

A trait lists required function signatures. Inside a requirement, `Self`
means the implementing type. The type's defining module declares the
promise, as in `struct Log: LineSource`, and supplies its operations as
ordinary functions with a first parameter named `self`. A public promise
needs public operations. Check each against the requirement there,
including parameter access, result type, failure and permitted loans.
A matching name in another module never adds a conformance. To adapt a
foreign reader, define a [local wrapper](lines.md#when-the-vendor-cant-change).

A bound such as `[S: LineSource]` brings its requirements into scope
in that generic body, just as an import brings in ordinary functions. Resolve `next(mut input)` from the declared bound
on the first argument, not the concrete type eventually passed by a
client. If an ordinary declaration of the same name is also in scope,
reject the ambiguous call. Write `LineSource.next(mut input)` to choose
the requirement or qualify the other function by its module. Adding an
import must never silently change which implementation runs.

Check a generic body once. Its callers supply a conforming type, not a
second opportunity to resolve names or inspect private fields. A bound
doesn't make a generic value copyable, storable beyond its loans or safe
for concurrent use. [Share](#which-calls-may-overlap) is a separate safety promise;
a user-defined trait with a similar name can't establish it.

### What gets stored

A bound constrains a type parameter. It isn't a field or a runtime
interface value. A table holding `P` owns the actual `P`, including any
configuration and dependencies. A scoped function parameter still
cannot be saved by that table. The [adapter controls](../comparisons.md#what-does-a-local-adapter-store)
measure one implementation, not a layout guarantee. No heap allocation,
type erasure or virtual dispatch is required by the declaration.

Keep this first design small: explicit conformance, inferred type
arguments and static requirements. No inheritance, global extension
search or default implementations. This paper grammar covers one bound
per parameter. Multiple bounds, runtime choice among unrelated types
and associated types aren't established by these programs.

## Read a nested signature

```text
fn apply(req: Request, run: fn(r: Request) -> Response from(r), tag: Int)
    -> Response from(req)
```

The inner `from(r)` can name only the callback's parameters. The comma
after it introduces `tag`, never a second source. The outer `from(req)`
belongs to `apply`. Parentheses replace the open-ended `from a, b` list.
A source is a parameter name, not an expression or a call. The grammar
recognizes the lists; checking their scope is a separate semantic step.

`mut visit: fn(Str) -> Unit` lets the visitor update its captures.
`visit: fn(mut Text) -> Unit` lets it change its argument. Only the first
needs `mut` on the callback at the call site. Neither promises an invocation
count. A function changing its mind about calling twice can still break a
library promise. For updates to a single accumulator, compare [explicit
state](callback-edits.md#does-mutation-need-new-syntax) before adding more
callback modes.

## Diagnostics the candidate owes the reader

| Edit | Proposed diagnostic and repair |
| --- | --- |
| Call `input.read_line(mut line, ...)` | Reading advances `input`. Use `read_line(mut input, mut line, ...)`. |
| Read `pending` after `show(pending?)` | The question mark consumed this result. Inspect it first or bind the successful value once and reuse that value. |
| Call `step.map_error(tag)` | `map_error` consumes the named result. Use `map_error(take step, tag)`; `step` is unavailable afterward. |
| Pass `read_line(mut input, line, ...)` | `read_line` replaces `line`. Pass `mut line`; the binding is already mutable. |
| Store `let pending = read().map_error(.Input)` | No destination enum is known here. Qualify the constructor, for example `Problem.Input`. |
| Remove `map_error(.Input)` in `report` | `?` found `ReadError`, but `report` returns `Problem`. Wrap the read error with `Problem.Input` before propagating. |
| Extract `write_line(line)?` into an ordinary function with no result | The helper has no error return. Give it `-> Result[Unit, IoError]` and return `write_line(line)` directly. Put `?` at the call in `main`. |
| Make `a` mutable and replace it before printing | `selected.name` still reads a possible result of `shorter(a, b)`. Print before replacing `a`, or copy the name first and handle allocation failure. |
| Return a view of a local queue | The local dies when `better` returns. Return a place backed by `a` or `b`, or change the API to return an owner. |
| Pass `mut` before a closure literal | A literal has no named binding to borrow. Pass it directly. A named callback instead needs `twice(mut step)` for exclusive access. |
| Update `count` in a callback passed to a read-only parameter | The caller lends read access to the callback. Use an exclusive visitor if supported, or return the update to the caller. Adding `mut` only at the call cannot change the imported signature. |
| Return a captured fallback from the server callback | `from(r)` permits a loan of this request, not the fallback. Return an owned body or change the interface to pass an explicit source. |
| Save a scoped predicate in a returned filter | The predicate is available only during this call. Finish filtering here or store a rule value with explicit dependencies. Adding `shared` permits overlap, not retention. |

## Limits of this draft

This is a reviewable slice, not a complete specification. The grammar does
not implement name resolution, access checking, inference or cost guarantees.
It omits constructs not needed to read these programs. In particular,
explicit operations on nested views and a generic method returning a
callback still need tests before extending the surface. The [collective
device callback](transpose.md#extract-the-exchange) is an optional experiment,
not a fourth host callback mode. See [what would change the decision](README.md#what-would-change-the-decision)
for the open questions.
