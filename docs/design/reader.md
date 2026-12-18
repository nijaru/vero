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
fn lines(take self: Stdin) -> Lines
fn lines(take self: Stdin, limit: Int) -> Lines
fn next(mut self: Lines) -> Result[Str?, ReadError] from(self)
fn max_by[S: LineSource](take input: S, key: fn(Str) -> Int) -> Result[Text?, ReadError]
fn max_by[S: LineSource](take input: S, key: fn(Str) -> Int, where: fn(Str) -> Bool) -> Result[Text?, ReadError]
fn read_line(mut input: Stdin, mut line: Text) -> Result[Bool, ReadError]
fn read_line(mut input: Stdin, mut line: Text, limit: Int) -> Result[Bool, ReadError]
fn swap(mut a: Text, mut b: Text) -> Unit
fn is_empty(self: Str) -> Bool
fn write_line(line: Str) -> Result[Unit, IoError]
fn write_line(line: Format) -> Result[Unit, IoError]
fn text(source: Str) -> Result[Text, StorageError]
fn text(source: Format) -> Result[Text, StorageError]
fn decoder(take input: Stdin) -> Decoder
fn decoder(take input: Stdin, limit: Int) -> Decoder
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

These are supported call forms, not a choice of an overloading mechanism.
Omitting `limit` allows a line to grow as storage permits. An explicit
limit counts bytes excluding LF; zero accepts only empty lines.

`next(mut lines)?` lends a line until its last use. The cursor cannot
advance while that line will still be read. It owns its reusable storage.
A decoder with only temporary callback storage cannot implement this
contract just by changing its signature.

`with_next` delivers one validated line, returns `Ok(None)` at EOF or
fails before a visit. The decoder honors the same optional byte limit as `lines`.
It does not inspect the callback's result. Use `while let Some(x) = ...`
to iterate over an optional. `replace` copies into reusable capacity and
leaves the old value intact on failure. `text` creates independent text. See [text and output](README.md#text-and-output)
for the two accepted input forms.

`normalize` creates an independent request. `into_owned` moves owned bytes
or copies borrowed ones. `respond` wraps the independent body without another
copy. Write `map_error(take step, tag)` for a named result. On a fresh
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

In `finalist`, bind the results of `shorter` to `left` and `right` before
calling `keep`. What markers are needed? What is `T` at that call? Can the caller close
one of the four queues before reading the winner? What would the loser
lose if the caller passed queue owners to `keep` instead? Would replacing
`keep` with `better` on the two local views return the same type?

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
