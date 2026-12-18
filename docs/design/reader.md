# Can a reader predict a callback edit?

Use the [working candidate](candidate.md) and the signatures below. These
are paper programs. Record a prediction before checking any implementation.

## Reader sheet

```text
fn inspect(step: fn(Str) -> Unit) -> Unit
fn twice(mut step: fn(Str) -> Unit) -> Unit
fn relay[R](line: Str, step: fn(Str) -> R) -> R
fn forward(req: Request, run: Handler) -> Response from(req)
type Handler = fn(req: Request) -> Response from(req)
fn pass[T](take input: T) -> T
fn relay_again[R](line: Str, step: fn(Str) -> R) -> R from(line)
```

`inspect` and `twice` each call their argument on `short` and then `longer`.
`relay` and `forward` each invoke once and return the result unchanged.
Assume a `var count = 0`, an owned local `label: Text`, a pre-existing
`let prior = label.view()` and an ordinary request `req`. `Str` is a borrowed
text view. Treat each edit independently. `pass` returns its transferred
argument. `relay_again` invokes once like `relay`.

| Edit | Predict acceptance, final value and any storage held live |
| --- | --- |
| A | `twice(\|s\| { count += 1 })` |
| B | `inspect(\|s\| { count += 1 })` |
| C | `twice(\|s\| { drop(take label) })` |
| D | Change the body of `twice` to save `step` in a global queue. |
| E | `relay("input", \|s\| s)` |
| F | `relay("input", \|s\| prior)` |
| G | `relay("input", \|s\| label.view())` |
| H | `forward(req, \|r\| Response(200, .Borrowed(r.path)))` |
| I | As H, but lend bytes from a captured local fallback instead of `r.path`. |
| J | `let saved = pass(take prior)`, then read `saved`. |
| K | `relay_again(prior, \|s\| s)` |

## Interfaces for the edits

`Text` owns bytes. A read parameter of type `Str` accepts `Text` as a
borrow of its current bytes, including at a dot call. This is the same
loan as `text.view()`, with no allocation or byte copy. A returned view
still needs a declared source. This convention cannot supply `mut Text`
or `take Text` from a `Str`. Mark an exclusive loan of a named callback
with `mut`. A fresh literal needs no access marker.

```text
fn stdin() -> Stdin
fn lines(take self: Stdin, limit: UInt? = None) -> Lines
fn next(mut self: Lines) -> Result[Str?, ReadError] from(self)
fn max_by[S: LineSource](mut input: S, key: fn(Str) -> Int, where: fn(Str) -> Bool = |line| true) -> Result[Text?, QueryError]
fn read_line(mut input: Stdin, mut line: Text, limit: UInt? = None) -> Result[Bool, ReadError]
fn swap[T](mut a: T from(b), mut b: T from(a)) -> Unit
fn is_empty(self: Str) -> Bool
fn write_line(line: Format) -> Result[Unit, IoError]
fn append_line(mut out: Writer, line: Format) -> Result[Unit, IoError]
fn report[E: Diagnostic](problem: E, context: Format = "") -> Unit
fn text(source: Format) -> Result[Text, StorageError]
fn decoder(take input: Stdin, limit: UInt? = None) -> Decoder
fn starts_with(self: Str, prefix: Str) -> Bool
fn byte_len(self: Str) -> Int
fn map_error[T, E, F](take self: Result[T, E], tag: fn(take E) -> F) -> Result[T, F]
fn with_next[R](mut self: Decoder, mut visit: fn(Str) -> R) -> Result[R?, ReadError]
fn replace(mut self: Text, source: Str) -> Result[Unit, StorageError]
fn record(status: Int) -> Result[Unit, AuditError]
fn normalize(req: Request) -> Result[Request, NormalizeError]
fn into_owned(take self: Response) -> Result[OwnedResponse, StorageError]
fn respond(take self: OwnedResponse) -> Response
fn serve[E: Diagnostic](address: Str, policy: OneShot, duration: Duration, run: shared fn(r: Request) -> Result[Response, E] from(r)) -> Result[Unit, ServeError]
```

Omit `where:` to rank every line. Omit `limit:` to allow growth as
storage permits. A supplied limit counts bytes excluding LF. Zero
accepts only empty lines; it isn't a sentinel for unlimited input.
Use an unsigned limit so a negative configuration must be rejected before reading.

`next(mut lines)?` lends a line until its last use. The cursor cannot
advance while that line will still be read. It owns its reusable storage.
A decoder with only temporary callback storage cannot implement this
contract just by changing its signature. `ReadError` is independent of
the buffer. A failure carrying the offending line would need the same
protection as a successful read. The [query](lines.md#what-the-libraries-promise)
wraps source errors in `QueryError.Read` and failures to keep a winner
in `QueryError.Save`. Only the former can indicate a terminal reader fault.

`swap` exchanges two disjoint values. Its [two permissions](retention.md#what-an-importer-can-rely-on)
refer to the incoming arguments, not the state halfway through the swap.
Neither `Text` nor `List[Text]` carries external loans. Don't infer
that exchanging two borrowed values detaches either one.

`with_next` delivers one validated line, returns `Ok(None)` at EOF or
fails before a visit. The decoder honors the same optional byte limit as `lines`.
It does not inspect the callback's result. Use `while let Some(x) = ...`
to iterate over an optional. `replace` copies into reusable capacity and
leaves the old value intact on failure. `text` creates independent text. See [text and output](README.md#text-and-output)
for the two accepted input forms.

`normalize` creates an independent request. `into_owned` moves owned bytes
or copies borrowed ones. `respond` wraps the independent body without another
copy. Write `map_error(take step, tag)` to move a named result. On a fresh
result, `read().map_error(tag)` passes the temporary directly.
In `fn main()`, use `?` to report and stop. A helper must handle the
failure or return it. A callback has its own return boundary, even inside
`main`. Use an explicit result when the caller needs to distinguish stages.
Replace a mutable binding with `a = value`. Error enums used for reporting here satisfy the
[diagnostic contract](candidate.md#what-can-a-command-report). Imports outside the examples may be omitted.
The server may call `run` concurrently and drains those calls before it
returns. Its error `E` must be reportable. `from(r)` covers both arms:
`serve` finishes using a handler error before releasing that request.
`ServeError` never borrows a request. You may define error enums and map
variants. Keep the audit before the socket write. State if your repair
changes the order of any fallible work.

## What a failed read leaves behind

Separate the bytes delivered to the caller, the next logical record
and the underlying descriptor after read-ahead. The standard reader
promises the following. A generic `LineSource` promises no recovery
position beyond what its own contract states.

| Outcome | Destination | Next operation |
| --- | --- | --- |
| Raw read of `n` bytes | Replace only the first `n` bytes. A short read is success. | Continue after that prefix. Zero means EOF only for a nonempty request. |
| Raw fault after delivering a prefix | Return that prefix as a short success. | Report the pending fault on the next nonempty read. A fault result delivers no bytes and leaves the destination unchanged. It does not prove an external source can rewind. |
| Valid line | Replace scratch text. LF is the delimiter; CR is data. | Continue after LF or at EOF. Empty lines are values. |
| EOF before a new line | No loan. Leave caller-supplied text unchanged. | Repeated reads give EOF. |
| Invalid UTF-8 within the limit | No line. Clear the logical length of caller scratch, not a separately saved winner. | Consume that record through LF or EOF. The same cursor can resume. |
| First excess byte, storage failure or underlying read fault | No line. Clear caller scratch. | Terminal for this line reader. Repeat the error without reading. Don't drain an unbounded record to look for LF. |

Check the byte limit before reporting malformed text. A fault before
the record is complete is not a final unterminated line. `read_line`
keeps pending input state on its stream, not in the caller's swappable
text. Reopening a handle on the same descriptor cannot recover discarded
read-ahead.

After `ok\n`, an invalid record and `last\n`, a caller that handles the
invalid record can still read `last`. A decoder that consumes a whole
frame before discovering a checksum failure cannot claim the same
position without a framing guarantee. Propagation stops both scans.
Neither automatically retries.

## Which declaration runs?

**One operation, one declaration.** A caller can add a limit without
changing imports or replacing a method. Resolve the [name](candidate.md#one-rule-for-the-first-argument)
once. A dot supplies the first argument. Check the supplied arguments
against that declaration; don't choose an overload by count or type.

| Caller | What changes |
| --- | --- |
| `stdin().lines()` | Read without a preset byte limit. |
| `stdin().lines(limit: 0)` | Reject the first nonempty line. |
| `(take input).lines(limit: 65536)` | Transfer a named stream without adding an import. |
| `cursor.next()?` | Advance a named cursor without importing `next`. |
| `max_by(mut input, byte_len)` | Rank every line. |
| `max_by(mut input, byte_len, where: is_warning)` | Rank only warnings. The predicate can borrow local state for the call. |

Use the [constructor rules](construction.md#ordinary-defaults-explicit-failure)
for labels and evaluation: evaluate supplied arguments once in written
order, then fill omissions in declaration order. A default must be
self-contained and infallible to construct, such as a constant or a
capture-free function. Check it in the defining module. It can't
silently move or mutate a caller's variable. Skipping a parameter
requires naming any later argument.

Omission and absence are different. `exact: Bool = false` always gives
the body a Boolean. `limit: UInt? = None` lets the body distinguish no
limit from zero. Keep the short call `lines(limit: 0)`. A [table
budget](names.md#only-specify-a-budget-when-there-is-one) and a forwarded
configuration need the same rule: `Counts(limit: 4096)` supplies a value;
`Counts(limit: configured)` can pass an existing optional unchanged.

Check the argument against a known parameter type first. If it expects
`T?`, an exact `T` may supply one `Some` under the same access rules as
the payload. Don't use wrapping to infer a generic type, skip a transfer,
or search for conversions. For [nested options](../comparisons.md#can-extraction-change-which-function-runs),
require explicit tags to distinguish `None` from `Some(None)`. This convenience doesn't apply to
results: a failed check must never turn into an implicit success.

Defaults belong to declarations, not function values. Passing `lines`
as a value gives the full two-parameter function. To supply a unary
callback use `|input| lines(take input)` where a consuming callback is
expected. Adding a defaulted parameter preserves direct calls, not
necessarily stored function types.

### Forward plain and formatted output

A wrapper that only forwards output needs no generic parameter:

```text
fn announce(line: Format) -> Result[Unit, IoError]
```

Pass either `sale.city` or `f"{sale.city}: {sale.left} left"` to
[the same function](formatting.md#prepare-once-then-write-data).
A `Str` parameter promises contiguous bytes, so it cannot accept the
second input directly. Use `Format` to stream it or `text(...)?` to
make the bytes independent. No [overload choice](../comparisons.md#can-extraction-change-which-function-runs)
changes when the call moves into a helper.

## Maintenance checks

1. Save `line.view()` instead of swapping the winning text. Read another
   line into the same buffer before printing the winner. Which operation
   conflicts? Does making the original read conversion explicit fix it?
2. A handler returns an error containing a view of the path. A new reporter
   queues that error for printing after the request is released. Can it
   use the original signature? Give a repair without changing the handler.

3. Now the router can reject a path before audit. Its error borrows the
   entire path it inspected. The handler normalized the request into a
   local buffer and already copies successful responses. Can the server
   report this error immediately after the handler returns? Assume the
   original request is still live. If the normalized path must survive,
   can the handler avoid a second copy?

## Select two winners

In `finalist`, replace the final `shorter(left, right)` with
`better(left, right, |x, y| x.depth < y.depth)`, then try `keep`
instead. What is `T` in each call? Can you inspect both local winners
after the call? Can the result escape? When can the caller close a
queue? Now pass the queue owners to `keep` instead.

## Extract a temporary

When a converter must return a known enum, `.Input` can name its
constructor. Without that context, qualify it as `Problem.Input`.
In a function returning `Result[Text, Problem]`, compare
`read().map_error(.Input)?` with storing the mapped result before deciding
whether to propagate. Which expression supplies the destination enum?

A helper returns a fresh `Result[Text, ReadError]`. Compare
`read().map_error(Problem.Input)` with extracting `let step = read()` and
then writing `step.map_error(Problem.Input)`. Does naming the result change
the required access? Now change the helper to return a view of a stored
result. Can either spelling transfer that result?

## Change the program

1. In the explicit CLI loop replace the destination buffer with a decoder that lends a
   line only inside a callback. Keep the winning line without retaining the
   whole input. Show what must happen if growing its storage fails.
2. In the selector replace the left queue after selection but before output.
   Print the original winner's name. What can you change at the call site
   without modifying either imported function?
3. In the service normalize the request into a local value before forwarding
   it. The response still has to be written after the handler returns.
   Which implementation should be rejected? Give a repair and name its cost.

For the combined edit, start with a handler returning `Result[Response, Failure]`
whose first line is `let local = normalize(req).map_error(.Normalize)?`.
`Failure.Normalize` takes one `NormalizeError`. A teammate
writes `let pending = normalize(req).map_error(.Normalize)` and wants to
inspect the result before deciding whether to forward. Explain what context
was lost. Instead store the raw result, then show the consuming call that
restores the original propagation. Does either edit change what the final
response may borrow?

For each edit, give the expected result or the location and reason for
rejection. Name the declaration you relied on. Mark anything the candidate
does not tell you rather than filling it in from another language.
