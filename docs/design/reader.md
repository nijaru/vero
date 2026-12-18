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
fn max_by[S: LineSource](mut input: S, key: fn(Str) -> Int, where: fn(Str) -> Bool = |line| true) -> Result[Text?, ReadError]
fn read_line(mut input: Stdin, mut line: Text, limit: UInt? = None) -> Result[Bool, ReadError]
fn swap[T](mut a: T from(b), mut b: T from(a)) -> Unit
fn is_empty(self: Str) -> Bool
fn write_line[T: Renderable](line: T) -> Result[Unit, IoError]
fn text[T: Renderable](source: T) -> Result[Text, StorageError]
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
fn serve[E](address: Str, policy: OneShot, duration: Duration, run: shared fn(r: Request) -> Result[Response, E] from(r)) -> Result[Unit, ServeError]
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
protection as a successful read.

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
Replace a mutable binding with `a = value`. Assume error enums in these
exercises are reportable. Imports outside the examples may be omitted.
The server may call `run` concurrently and drains those calls before it
returns. Its error `E` must be reportable. `from(r)` covers both arms:
`serve` finishes using a handler error before releasing that request.
`ServeError` never borrows a request. You may define error enums and map
variants. Keep the audit before the socket write. State if your repair
changes the order of any fallible work.

## Which declaration runs?

**One operation, one declaration.** A caller can add a limit without
changing imports or replacing a method. Resolve the [name](candidate.md#one-rule-for-the-first-argument)
once. A dot supplies the first argument. Check the supplied arguments
against that declaration; don't choose an overload by count or type.

| Caller | What changes |
| --- | --- |
| `stdin().lines()` | Read without a preset byte limit. |
| `stdin().lines(limit: 0)` | Reject the first nonempty line. |
| `lines(take input, limit: 65536)` | Same operation. Transfer the named stream explicitly. |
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
limit from zero. At an argument expecting `T?`, a value of exactly `T`
supplies `Some(value)` under ordinary access rules. An existing optional
passes through unchanged. No conversion search or implicit unwrapping.

Defaults belong to declarations, not function values. Passing `lines`
as a value gives the full two-parameter function. To supply a unary
callback use `|input| lines(take input)` where a consuming callback is
expected. Adding a defaulted parameter preserves direct calls, not
necessarily stored function types.

### Forward plain and formatted output

A plain string and a format literal both supply **one** argument. Use
one static bound rather than two same-count declarations:

```text
fn announce[T: Renderable](line: T) -> Result[Unit, IoError]
```

Its entire body is `write_line(line)`. The caller can pass `sale.city`
or `f"{sale.city}: {sale.left} left"` without building an owned string.
The wrapper needs no knowledge of the literal's private layout. A
wrapper taking only `Str` cannot forward the second input: **expected
text bytes, found a format. Accept a renderable input to stream it, or
use text(...) and handle storage failure.**

[`Renderable`](formatting.md#prepare-once-then-write-data) is an
ordinary library trait. A plain string, a format literal or an imported
type can supply a borrowed description. Only the destination requests
it. No user formatter runs as the writer walks its pieces. A wrapper
checks once under the bound; no extra conversion, dispatch by argument
type or snapshot appears when forwarding.

This costs a library trait and a data representation. Distinct names such as `write_format`
would avoid it but force the wrapper to split or allocate. Ranking a
more specific overload can make a direct call and the same call inside
a [generic wrapper](../comparisons.md#can-extraction-change-which-function-runs)
disagree. For these programs, keep one operation and one failure contract.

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
