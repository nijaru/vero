# Design 10 · Reference programs and rules

Reference baseline for [Design 11](next.md#changes-from-design-10).
The later design supersedes the rules here on stored functions, callback
access, effects, loan elision and private representations.
The [booking review](booking-review.md)
follows one application as it grows. Here, start with the program
closest to your edit:

| Program | Change | Rule to check |
| --- | --- | --- |
| [Column sum](#sum-a-column) | Reuse the calculation in a spreadsheet | Separate invalid input from overflow |
| [Word frequencies](#count-words-on-a-stream) | Switch from whole input to line storage | Keep keys without retaining the input |
| [Warning command](#a-command-that-reports-the-longest-warning) | Reuse buffers or distinguish partial output | [Inspect or propagate a result](#inspect-first-propagate-once) |
| [Dashboard](collections.md#keep-the-last-successful-display) | Keep history through a refresh | [Which loans survive a call?](#which-loans-survive-a-call) |
| [Booking statement](statement.md) | Save a row after a sale | [What survives a failed save?](booking-review.md#what-survives-a-failed-save) |
| [Queue selector](#a-library-that-selects-without-copying) | Replace a queue before printing | [When an owner can change](#when-is-an-owner-free-to-change) |
| [Echo service](#a-service-that-records-a-decision-before-writing) | Overlap handlers or keep a reply | [Sharing](#which-calls-may-overlap) and [detachment](#when-can-the-caller-reuse-the-request) |

## Language boundary

Read the programs below and the rules here as **one design**. Where a
comparison predates Design 11, apply the [newer decisions](next.md#changes-from-design-10) first. The [current
specification](../spec/README.md) still governs installed programs.
References to it below carry forward specific rules, not whole chapters.

### From a file to a package

Keep the [package and file model](../spec/01-syntax-and-modules.md#packages-and-source-files).
A single file can run on its own. Files in a module share declarations,
imports are file-local and `pub` marks the public surface. Re-exporting
a name preserves identity and obligations. Dependencies form an acyclic
module graph. No import runs user initialization code.

Use braces, newline-separated statements, `//` comments, a final
expression for a block value and `()` for `Unit`. Keep ordinary arithmetic,
comparison and short-circuit [precedence](../spec/01-syntax-and-modules.md#operator-precedence).
`if` and exhaustive `match` join branches at one type; an exiting branch
needs no dummy value. `loop`, `while` and `for` have lexical `break`,
`continue` and `return`. A callback starts a new function boundary.
There is no implicit fallthrough between cases.

Resolve a name before checking arguments. No arity or type overloads,
extension search through imports, implicit constructors or conversion
chains. Use [the same labels and evaluation order](construction.md#ordinary-defaults-explicit-failure)
for value construction and calls. A public record with no input list
exposes its fields. An input list exposes only construction; `private`
requires a factory. A checked factory returns a result, never a partly
initialized value. Changing a default or a private type's [loan or
sharing guarantees](#what-crosses-a-private-boundary) can change clients
without changing the spelling of a call.

### Values, decisions and cleanup

- **Numbers.** `Int` and `UInt` are native-width. Use explicit widths
  such as `I64`, `U8` and `F32` for protocols and compute. Unconstrained
  literals default to `Int` and `F64`. Keep the [defined arithmetic](../spec/07-numerics-and-text.md#defined-numerics)
  rules for operators, not today's method names. Integer overflow traps
  in every build. Use `checked_add`, `checked_sub` and `checked_mul` for
  optional results, explicit wrapping or saturation for those policies.
  Parsing returns an error. Numeric conversions are explicit.
- **Absence and failure.** `T?` is `Option[T]`. Only a [known argument
  slot](reader.md#which-declaration-runs) may insert one `Some`. Nested
  options need explicit tags. `Result[T, E]` is the only recoverable
  failure convention. Handle it, propagate it or pass it on; a discarded
  expression cannot silently lose its failure. `?` consumes a result,
  never an option. Use `if let` or `match` for absence. No inferred
  exception sets or automatic error conversion.
- **Lifetime.** Reads end at last dependent use, including deferred work.
  Moving a field leaves that field unavailable until initialized again.
  Don't split a value with custom destruction. Evaluate a replacement
  before destroying the previous value. On an ordinary exit, protect the
  outgoing value, then run deferred actions and destroy remaining owners
  in reverse registration order, exactly once. A deferred action cannot
  transfer control out. Destruction cannot report a recoverable failure;
  [finish explicitly](owners.md#what-if-the-last-write-fails) when completion
  matters. A trap terminates the program without a cleanup guarantee.
- **Failure during a call.** Acquire arguments as evaluated, left to right.
  If a later argument fails, the callee never starts. Release earlier
  temporaries and transferred owners; a moved binding doesn't come back.
  Once the body starts, its writes stand on either outcome. Returning an
  owner on refusal requires a payload, not a promise to undo a move.

### Storage and abstraction

An `Array[T, N]` owns a fixed sequence inline. Its length is part of
the type; a literal determines it without a separate annotation.
Use `Array[U8, 16]` when an operation needs exactly sixteen bytes.
Use `[const N: UInt]` to preserve an inferred length across a generic
call. A length must fit the target and the array layout must be
representable. For ordinary scans, `[T]` is a bounded sequence view,
not a request to allocate or copy. Arrays and lists supply
it without materialization. Indexing checks bounds. Exclusive slices
must be disjoint; use a checked split for runtime boundaries. A list
owns growable slots. One [list contract](collections.md#decision) covers
owned and borrowing elements. A map owns stable keys; a borrowed lookup
is not an insertion. Empty containers need no backing allocation.
Growth, snapshots and explicit dynamic allocation report failure.
No copy runs a clone, allocator, destructor or reference-count operation.
A read does not imply purity. A `let` binding cannot be reassigned but
can be transferred; `var` permits replacement, not overlapping loans.
`take` ends use of the named value even when a copy would be legal.
A fresh value can supply an exclusive argument for the call, never
a loan that outlives the temporary.

Use a concrete stored value for a policy, a closed enum for a runtime
choice, a scoped function for behavior lent by the caller and a static
trait for an operation a type promises. A named top-level function can
be passed without an environment. There is no implicit boxing, general
escaping closure, runtime trait object, inheritance or specialization by
argument type. A library needing a stored policy owns its context;
it cannot extend a scoped callback's lifetime. A foreign function pointer
is not a way to erase a closure's captures.

### Overlap and completion

Use [joined work](compute.md#5-use-more-cpu-workers) and [shared
handlers](#which-calls-may-overlap). A transfer requires `Send` across
workers, a common read requires `Share`, and two exclusive accesses
need disjoint storage. Preserve [host visibility](../spec/08-concurrency-and-compute.md#host-visibility):
admission publishes inputs; completion publishes worker writes before
the caller resumes. A cancellation request is neither completion nor
rollback. On cancellation stop admitting work, request cancellation of
accepted work and drain it before releasing its backing. A blocked
foreign call can delay that exit. No detached loans or registration
that outlives the helper that accepted a scoped callback.

Use explicit [vector lanes, parallel chunks and device placement](compute.md).
An ordinary loop never authorizes relaxed arithmetic, a different
reduction tree or a device transfer. Joined device calls end access
before return. An asynchronous submission transfers independent owners;
the runtime must [retire accepted work](compute.md#who-can-recycle-the-buffer)
even if the observer disappears. No implicit CPU fallback. The baseline
admits checked per-element kernels, not arbitrary barriers or user-defined
collectives.

### Crossing a machine boundary

Keep lexical [unsafe blocks](../spec/09-representation-and-tooling.md#unsafe-operations)
and the [target C ABI](../spec/09-representation-and-tooling.md#foreign-interfaces),
with the scalar names above and `Unit` for a void return.
`extern "C"` selects the calling convention, `@repr(C)` the record
layout. Neither proves validity, ownership or thread safety. Pass
ABI scalars, raw pointers, compatible function pointers and eligible
layout-declared records. Validate tags, ranges and UTF-8 before building
safe values. Never assume an option, result, list, view or closure has
a C representation. No unwinding across the boundary.

An unsafe operation requires a local `unsafe { ... }` even inside an
`unsafe fn`. A safe wrapper must establish alignment, bounds, provenance,
aliasing and lifetime, including access after the call. A synchronous
checksum may borrow a byte slice. Changing the same C library to queue
the pointer invalidates that wrapper. Move independent storage to a
registration that keeps it until foreign quiescence, or make the caller
responsible through an unsafe interface. Returning an error or dropping
a token is not evidence that C has stopped reading.

## Pocket reference

| Form | Meaning |
| --- | --- |
| `import timetable.{Trip, book}` | Bring public names into this file. Import the operations and types you use, not their private dependencies. |
| `lines(take input, limit: 0)` | [One function per name](reader.md#which-declaration-runs) in a module. Omit defaulted arguments or supply them by name. |
| `let x`, `var x` | Bind once or allow mutation. Give an [empty initial state](live-frame.md) a type when needed: `var current: Frame? = None`. |
| `Desk(seats: 1)` | [Construct a value](construction.md) from public inputs. A separate input list hides the stored fields; `private` hides the field constructor too. |
| `f"{city}: {left} left"` | [Format](formatting.md) with borrowed text and copied integers. Use `print` to print or `text` for a [snapshot](booking-review.md#text-and-output) that doesn't pin unrelated input. |
| `var rows: List[Text] = List()` | Start an empty [growable collection](collections.md). A list owns slots; `push(mut rows, take row)?` transfers the element and can fail to grow. |
| `for line? in stdin().lines()` | [Propagate each failed read](iteration.md#from-a-file-filter-to-a-compressed-stream). A named cursor requires `in mut cursor`. Use `next(mut cursor)` directly to recover or pause. |
| `for x in items`, `for x in mut items` | Read each entry or lend it exclusively for one iteration. Neither form takes the collection. [Saving a view](#what-can-a-loop-keep) depends on its backing. |
| `pub fn shorter(a: Queue, b: Queue) -> view Queue from(a, b)` | Publish the inputs, result and possible backing. Omit the result for `Unit`, not to infer public failures. |
| `x: T`, `mut x: T`, `take x: T` | Read, lend exclusive access, transfer ownership. An unmarked name can supply a read or a proven copy, never a move. |
| `stdin().lines()`, `(take input).lines()` | A [dot call](#one-rule-for-the-first-argument) supplies the first argument. A fresh owner can move. A method can mutate a writable receiver. Moving a named owner, including a field, requires `take`. |
| `view T from(a, b)` | Read either input without becoming its owner. Keep both protected until the result's last use. `from` also bounds loans inside a returned container. |
| `mut rows: List[T] from(item)` | [Proposed retention contract](retention.md): the list may keep backing from the item on success or failure. Today's compiler requires independent list elements. |
| `Text`, `Str`, `text(name)?` | Owned text, a read of existing bytes, an independent snapshot. A `Str` parameter can read a `Text` without copying. |
| `if let Some(x) = value` | Inspect a named value or receive a payload from a fresh one. Nest patterns to select one case, as in `Err(Format(reason))`. |
| `match take outcome` | Consume a named enum and bind the active payload by value. Match fresh results directly. Handle every variant. |
| `Result[T, E]` | A value to return, store or match. `pending?` consumes it and forwards exactly `E` at the nearest result boundary; it never crosses a closure. `map_error` changes the error and forwards the successful value with existing dependencies. |
| `fn main()` | Direct `?` reports failure and exits after cleanup. Fall through for success unless [a problem was reported](statement.md). A typed `main` instead returns its declared result to the launcher. |
| `fn better[T](...)` | Write one algorithm for any `T`. Use only operations the signature promises. |
| `[S: LineSource]` | Require a [static promise](#when-a-generic-needs-a-trait) from the type, not a runtime interface object. |
| `fn(T) -> R` | Borrow a repeatable callable for this call. Its environment is read-only. `mut step: fn(T) -> R` instead grants exclusive access to that environment. Neither permits storing the callable after return or moving a capture out. |
| `shared fn(T) -> R` | Allow concurrent invocations during this call. All must finish before return. The environment must support concurrent access. |

## Sum a column

Read one signed decimal amount in cents per line. Print a total only
after every row succeeds.

```text
// main
import amounts.add
import std.io.stdin

fn main() {
    var total = 0
    for line? in stdin().lines() {
        total = add(total, line)?
    }
    print(f"{total}")?
}
```

A spreadsheet can use the same function and mark a bad cell instead
of stopping. The assignment happens only on success, so the previous
total survives without a rollback rule.

```text
// amounts
import std.num.{parse_int, NumberError}

pub enum Problem { Invalid(NumberError), Overflow }

pub fn add(total: Int, cell: Str) -> Result[Int, Problem] {
    let amount = parse_int(cell).map_error(.Invalid)?
    total.checked_add(amount).ok_or(Problem.Overflow)
}
```

`-2` followed by `5` prints `3`. Empty input prints `0`. A blank or
out-of-range cell is invalid. Adding one to the largest `Int` is
`Overflow`. Neither error borrows the row. The application knows what the absence of a sum means.
[`ok_or`](../stdlib/core.md#option-and-result) turns `None` into the supplied
error and returns a present sum as `Ok`. The error argument is evaluated
even on success. A constant tag is cheap; use a branch if constructing
the diagnostic would allocate or consume an owner.

## Count words on a stream

Print counts in order of first appearance. Use the same [table](names.md#give-one-rule-to-the-whole-table)
as the log counter. Words are maximal runs separated by Unicode
whitespace, so a line boundary can't split a word.

```text
import std.io.stdin
import std.text.words
import tally.{Counts, record, print_rows}

fn main() {
    var counts = Counts()
    for line? in stdin().lines() {
        for word in words(line) {
            record(mut counts, word)?
        }
    }
    print_rows(counts)?
}
```

For `red blue` then `red`, print `red 2` then `blue 1`. A late decoding
error prints nothing. A failed write can leave a prefix. The longest
line and the table must fit, not the whole document. A new key costs
a copy; a repeated one doesn't. Saving a slice of the line instead
would break `record`'s public promise not to retain its argument.

The outer loop can fail while obtaining a line. The inner loop reads
stable bytes and can't fail to obtain a word. The last `?` belongs to
the table update. A bad line stops before the inner loop; a failed
update stops before another read.

### Reuse the counter in an editor

The editor already has a selection in memory. It wants a new table
only if the whole selection succeeds. Extract the part that both
callers need, not the stream loop.

```text
// frequency
import std.text.words
import tally.{Counts, Problem, record}

pub fn add_words(mut counts: Counts, source: Str) -> Result[Unit, Problem] {
    for word in words(source) {
        record(mut counts, word)?
    }
    Ok(())
}
```

In the command, import `frequency.add_words` instead of `std.text.words`
and `tally.record`. Replace the inner loop with `add_words(mut counts, line)?`.
The editor imports the same operation:

```text
// editor
import frequency.add_words
import tally.{Counts, Problem}

pub fn frequencies(selection: Str) -> Result[Counts, Problem] {
    var counts = Counts()
    add_words(mut counts, selection)?
    Ok(take counts)
}
```

A selection can contain newlines. Feeding `"red blue"` and `"red"`
as two lines must agree with one selection `"red blue\nred"`. Splitting
`"blue"` into `"bl"` and `"ue"` instead would count two words. The helper
accepts complete text, not arbitrary chunks.

Two decisions follow. **Don't generalize the source.** Neither caller
needs a reader trait here. A [generic reader](lines.md#what-the-command-writes)
earns its bound when the library itself advances different sources.
**Don't infer a transactional update from `?`.** If adding the second
word fails, the first update remains in `counts`. Both callers keep that
table private until success. The editor can still display the previous
table and release the selection: neither the new table nor `Problem`
depends on it. An implementation that saved word views would need to
change the public contract of `add_words` and would break the refill loop.

## A command that reports the longest warning

```text
import query.max_by
import std.io.stdin
import std.text.byte_len

fn main() {
    let best = max_by(stdin().lines(), byte_len, where: |line| line.starts_with("WARN "))?

    if let Some(line) = best {
        print(line)?
    }
}
```

Print the first longest warning by byte length, or nothing if none
matched. Read to EOF before printing: a late input error means no
output. Omit `where:` to rank every line. `if let` inspects the
optional winner without moving it.

Both calls can fail. Here `?` reports the error and stops the command.
Removing it leaves a result to handle, not permission to discard it.
The [library version](#when-the-caller-needs-to-recover) below tells
a caller which operation failed.

`lines()` takes the stream. `max_by` advances the reader and returns
`Result[Text?, QueryError]`. For a named cursor, pass `mut input`. The
cursor remains yours even on error; the scan doesn't rewind it.
The test runs once per validated line, the key once per match. Both finish during the call. A [delayed filter](lines.md#keep-a-prefix-for-later)
instead needs to store the source and its rule.

The reader can reuse a line buffer. The query needs only a winner
buffer and a score, but [every improvement may cost a copy](lines.md#what-the-constraint-doesnt-buy).
Either buffer can fail to grow. [`QueryError.Read`](lines.md#what-the-libraries-promise)
identifies a source failure; `QueryError.Save` means the line was read
but couldn't be saved. Both errors own their diagnostic data. To reject oversized records, even
nonmatches, use `stdin().lines(limit: 65536)`. That's the [comparison
limit](booking-review.md#1-cli-retain-the-longest-warning), not a default.

### When the caller wants the buffers

Use the same input contract directly to supply reusable storage or make
additional decisions on each line. This version exploits one fact about
this predicate: an empty line cannot win. It is not a general substitute
for an optional result.

```text
import std.io.{stdin, read_line}
import std.memory.swap

fn main() {
    var input = stdin()
    var line = Text()
    var best = Text()

    while read_line(mut input, mut line)? {
        if line.starts_with("WARN ") and line.byte_len() > best.byte_len() {
            swap(mut best, mut line)
        }
    }

    if not best.is_empty() { print(best)? }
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

With `read_line(mut input, mut line, limit: 65536)?`, count bytes,
not characters or capacity. Reject the first excess byte even when
the [sender leaves the pipe open](../comparisons.md#bound-a-line-on-an-open-pipe).
This bounds record storage, not the raw stream offset after buffering.

A failed read may change `line`, but cannot touch `best`. `swap` exchanges
two `Text` owners in constant time without allocation or failure. Capacity
travels with the contents. A winner's external buffer stays in place; a
bounded inline representation may move with its owner. This is a contract
of `Text`, not a promise that swapping arbitrary inline arrays is cheap.
[Goose's two-slot alternative](../comparisons.md#two-growing-buffers-without-a-heap-allocator)
avoids swapping the values at all. Equal lengths keep the first match.
Empty text cannot be a warning. `print` checks the writes to unbuffered stdout. Failure
may leave partial output and never triggers automatic replay. For several
writes, [check completion once](owners.md#what-if-the-last-write-fails)
without flushing on an early error.

### When the caller needs to recover

Changing buffer policy did not change error handling. Now make a different
edit: expose the command as a library operation. A caller needs to know
whether output might already have started. Keep the high-level scan.

```text
import query.{max_by, QueryError}
import std.io.{Lines, IoError}
import std.text.byte_len

pub enum Problem { Scan(QueryError), Output(IoError) }

pub fn report(mut input: Lines) -> Result[Unit, Problem] {
    let best = max_by(mut input, byte_len, where: |line| line.starts_with("WARN "))
        .map_error(.Scan)?

    if let Some(line) = best {
        return print(line).map_error(.Output)
    }
    Ok(())
}
```

`Scan` guarantees no output was attempted. `Output` does not. A caller
can now store the outcome or match those cases. The default command does
neither. It reports each operation's own diagnostic, not an inferred stage
or a stable machine-readable label. If the label matters, use `report`.
A thin command calls `report(stdin().lines())?`. An operator can impose
a limit at the same call: `report(stdin().lines(limit: 65536))?`.
A caller that already read a header passes `report(mut cursor)?`.
It keeps the cursor and any read-ahead even on failure. Taking `Stdin`
here would prevent that reuse and force the library to choose the limit.
Keep the concrete cursor until a second source needs the same report;
then [generalize just the input](lines.md#what-the-libraries-promise).

Only the designated entry point gets this default. Omitting a result on
an ordinary function means `Unit`, not an inferred set of errors. A `?`
inside a closure cannot escape to `main`. The entry point is not a helper
other code can call to terminate the process. Its direct `?` sites each
need a reportable error, not a common type. Report while borrowed details
are live, then unwind ordinary scopes once in reverse order. A diagnostic
write failure still means failure; do not recursively report it or retry
the original operation. An explicit `main() -> Result[Unit, E]` keeps
ordinary exact propagation and reports only the returned error.

### What can a command report?

`Diagnostic` is a prelude capability for a bounded description, not a
requirement on `Result`. An enum supplies its case and the descriptions
of its payloads. Transparent records supply their fields in declaration
order. The built-in leaves are unit, Booleans, integers, redacted text
and standard error descriptions. `Str` and `Text` contribute a fixed
placeholder, never their bytes. For example, `AfterSale(2)` reports the case and
line number. A private representation does not expose fields. An error
such as `Rejected(Str)` can identify the rejection without logging
untrusted input. To show the path, supply it explicitly as context.
Map an unsuitable payload to a public code or handle it explicitly.
A generic operation that reports an unknown error must require
`E: Diagnostic`; one that only propagates it need not.

In `std.process`, `fn report[E: Diagnostic](problem: E, context: Format = "")`
reads its arguments now, marks the process unsuccessful and attempts
one stderr diagnostic. It returns `Unit` and retains neither argument.
The optional context is deliberate user-supplied text. A command can
[continue after a failed input](archive-report.md#the-command) with
`report(problem, context: path)`. A direct `?` in untyped `main` instead
reports and exits. An HTTP handler's error is logged by the server
under its own policy, not by calling the process reporter.

Keep the [output guarantees](owners.md#what-if-the-last-write-fails)
distinct. `print(line)` includes checked completion on standard
output. `print(line, to: mut out)` leaves completion to the writer's
owner. They are not two arities of one function.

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

fn main() {
    let a = Queue("east", 4)
    let b = Queue("west", 4)
    let selected = shorter(a, b)
    print(selected.name)?
}
```

`Queue` uses field order. Literal `Text` starts with static bytes. `better` tests
right against left once. A tie prints `east`. Adding a socket to each queue
changes construction, not selection. Neither owner moves.

When the declared result is `view T`, returning a readable place of
type `T` supplies the view. An existing view forwards unchanged. There is no general conversion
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
import std.text.text

fn main() {
    var a = Queue("east", 4)
    let b = Queue("west", 4)
    let saved = text(shorter(a, b).name)?
    a = Queue("north", 2)
    print(saved)?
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
fn local[E: Diagnostic](run: shared fn(r: Request) -> Result[Response, E] from(r))
    -> Result[Unit, ServeError]
```

Here `E` is `AuditError`, an independent error. The outer `?` sees only
`ServeError`. The handler's failure belongs to one connection. A
different `E` can borrow the path: the server must handle it there,
not send it to a different worker or keep it after request cleanup.
Extracting the closure into a public function requires naming its
result and source again.

`echo` lends the path before the query. `audited` takes the reply,
not a callback or a request. It forwards any existing loan without a
second `from`. Naming the intermediate value changes the call to
`audited(take reply)`, not the lifetime of the request.

While the outcome is pending, keep the request for the possible
response. On `Err(AuditError)` that loan ends if nothing else needs
it. On success keep the request through writing, or [detach the data](#when-can-the-caller-reuse-the-request).
A borrowed error instead keeps the request through reporting. Neither
borrowed payload can escape in `ServeError`.

An audit failure prevents writing. A failed write doesn't undo the
audit. Never rerun the handler to repair a partial response. Starting
a response at most once is a [server promise](../comparisons.md#can-one-audit-lead-to-two-writes),
not a property of `Result`. To include routes that might omit `audited`,
[record at the gateway](callback-edits.md#record-every-reply).

The [fixture](booking-review.md#3-service-echo-one-path-per-connection) reserves
capacity before accepting. On dispatch refusal the acceptor closes
the socket. A slot stays occupied until close. Stop admission before
drain, including on expiry. The [loopback checks](../comparisons.md#count-accepted-connections-through-close)
distinguish handler return, write completion and socket release.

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
such as `pub struct Config(code: Int): Share { code: Int = code }` must satisfy the check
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

## Ownership across calls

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

On either a result or a writable destination, `from(value x)` limits
the permission to incoming dependencies **inside** `x`. It never
permits a new loan of the argument's storage. Each source is independent:
`from(value rows, fallback)` permits existing loans from the list and
a fresh borrow of the fallback. The modifier is contextual:
`from(value)` names a parameter called `value`. For example, a
[map update](names.md#one-lookup-contract-for-names-and-order-ids) can
keep the document named by a copied descriptor, not the local variable
containing the descriptor. A result cannot name a consumed parameter as
a fresh source; it already inherits that parameter's incoming loans.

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

### What can a loop keep?

Read the [warning collector](collections.md#change-the-source-to-a-stable-batch)
from the use of the name back to its owner:

| What the caller saves | What must still be there when it reads the name? |
| --- | --- |
| `text(name)?` | The new text. The reader can refill and the panel can replace the batch. |
| A view into a line owned by the batch | The original line. Replacing its slot could destroy the bytes. |
| A descriptor copied from a table of views into a document | The document. The descriptor doesn't need the old table slot. |
| A view of a stream's scratch line | The current contents of that buffer. Don't keep the view across the next refill. |

A loop evaluates the source once. A temporary can supply an entire
traversal without living long enough to back the caller's result.
A stable sequence lends a known element of its storage. An arbitrary
producer can instead lend a temporary for one visit. A read-only
parameter alone doesn't give a callback permission to save it.

This is the design rule. [Isolated builds](collections.md#which-owner-does-a-saved-name-keep-alive)
tested direct return and insertion. A broad `from(lines)` can safely keep the
whole table borrowed. There is no extra syntax for excluding the
storage of a borrowed slice while keeping only its elements' loans. For [removal](collections.md#what-must-the-removal-interface-say),
`from(value rows)` means only incoming dependencies, not a new loan
of the owner's slots. A slice already carries its backing store;
the same annotation cannot detach it.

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
| `Text`, `OwnedResponse`, `ReadError`, `AuditError`, `StorageError`, [saved `Row`](statement.md#hide-the-saved-row-without-hiding-its-loans) | No. They can still lend their own storage to a reader. |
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
is invalid in the provider even on a clean build. The [Rust controls](../comparisons.md#when-is-immediate-reporting-too-late)
express that distinction with explicit lifetimes.

**Change a private diagnostic from an offset to a line excerpt.**
The [current compiler comparison](../comparisons.md#can-an-importer-predict-when-a-diagnostic-releases-the-reader)
shows why a list of possible sources alone isn't enough. In the
candidate, check the change at three boundaries:

1. **Provider.** A private `Fault` field now holds `Str`. Publish that
   `Fault` can carry a loan, not the field name. If `reject(line: Str)`
   returns that line in its error, require `Result[Unit, Fault] from(line)`.
   Without it, reject the return. Keeping an offset avoids the loan.
2. **Generic wrapper.** `validate[S: LineSource](mut input: S)` propagates
   the error. Require `from(input)` on its result or convert to an
   independent error there. Check the wrapper once, not per reader.
3. **Caller.** If both sources were already declared, neither function
   header has to change. The new payload fact alone can invalidate
   refill before display. Point to the refill, the call that lent the
   reader and the later display. Display first or save independent text.

Recheck clients that rely on the changed fact through a wrapper or
re-export. Substituting one independent representation for another
doesn't by itself change this loan contract. It can still affect layout
or require rebuilding native code.

## When failure returns the input

The [print spooler](spool.md) consumes the batch. `Full(back)` returns
it for local fallback. The cancellation edit adds `Stopped(back)`:
the caller gets the bytes back but the operator asked not to print.
`Unconfirmed` returns no batch. Rebuilding one from disk could print
twice. Ownership answers who has the bytes, not whether to send them.

The [booking client](booking-service.md#show-one-attempt-to-the-buyer)
can use `exchange(order)?` because a contact error leaves the same
order pending. A complete `Busy` reply settles one attempt, not any
earlier attempt. The desk remembers purchase IDs; the queue doesn't
remember jobs. Neither retry policy follows from `Result`.

## What moves when the winner is a view?

The router now compares the winners of two pairs. Use the same
operation in both rounds:

```text
// routing, with Queue and shorter as above
pub fn finalist(a: Queue, b: Queue, c: Queue, d: Queue)
    -> view Queue from(a, b, c, d) {
    let left = shorter(a, b)
    let right = shorter(c, d)
    shorter(left, right)
}
```

Import `finalist` instead of `shorter` in the client and pass two
more live queues. Four equal depths still print `east`. Three
comparisons, no queue copies, no closes. Inspecting both finalists
after the last comparison is fine. Closing any of the four possible
winners before reading the result isn't.

**Follow the parameter type.** `shorter` reads a `Queue`. A
`view Queue` already gives that access. The result can therefore
borrow the original queue, not the local binding that supplied the
read. This doesn't let the caller mutate or take the queue.

In contrast, calling generic `better(left, right, ...)` directly
infers `T = view Queue` from the arguments. It borrows the descriptors
themselves. That outer view cannot escape the locals. Don't infer a
different `T` from the desired lifetime or silently remove a layer
on return.

A different job **does** need a by-value selector: accept two
owners and dispose of the loser. In `select`:

```text
pub fn keep[T](take a: T, take b: T, before: fn(T, T) -> Bool) -> T {
    if before(b, a) { return take b }
    take a
}
```

`keep(take a, take b, ...)` on owned queues closes the loser.
`keep(left, right, ...)` copies two read descriptors and discards
one copy. It closes nothing. The [separate-crate comparison](../comparisons.md#which-value-did-the-selector-borrow)
tests both jobs. The router needn't import `keep` just to run
another round.

`take` ends use of the original value even when a copy was possible.
It transfers the value as it stands and grants no extra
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

Reject a bare result statement, a wildcard assignment of a result,
and a result binding never used. For a fresh result, `if let Err(e)`
handles **every** failure; the unmatched success is dropped. Reject
`if let Ok(x) = read()` without an error branch and
`if let Err(Format(e)) = read()` when other errors would fall through.
Bind the result first to inspect one case and then propagate the rest,
as above. A named inspection must not stand in for handling the
unmatched error paths. An exhaustive match can explicitly choose to
do nothing in an arm.

This is not a proof of business-level completion. Passing an outcome
to another operation or storing it in an aggregate is a use. A
[completion record](completion.md#what-the-application-should-know)
can carry both a delivery result and a close result; the language
doesn't prove that a display shows both. A destructor never propagates
a pending error.

## Name the stage, not the enum twice

`report` already names `Problem`. In `max_by(...).map_error(.Scan)?`,
`?` requires exactly that error type. The signature of `map_error` therefore
expects a converter `fn(take QueryError) -> Problem`. In this position
`.Scan` means the constructor `Problem.Scan`. The final `print`
gets the same context from the declared return type, without a `?`.

This is a rule for **constructor references**, not a special case for
errors. When the expected callable returns a known enum, look up a leading
`.Case` in that enum and check the constructor against the entire callable
signature. Do not search imports, guess from the payload type, or use later
statements to infer an earlier binding. With no destination yet, write
`let pending = max_by(mut input, byte_len).map_error(Problem.Scan)`.
Store, match or return the result without running the query again.

Why keep `map_error`? A shorter `max_by(mut input, byte_len)?Scan` would combine conversion
and early return. It would need a second form for storing the outcome or
returning it directly. Inferring the stage from the payload type would fail as
soon as [two operations report the same error](callback-edits.md#two-failures-one-error-type).
Keep one consuming operation that works in all three positions. Its success
path forwards the value and any existing loans. Only failure calls the
converter, once. `?` alone never converts.

## One rule for the first argument

**A dot call supplies the first argument.** Check it
like any other argument. A read parameter borrows. A `take` parameter
can receive an unmarked named place only by [copying its value](collections.md#does-insertion-need-take).
The caller must know the type permits that copy. Neither last use
nor a particular generic instantiation supplies that proof.
Dot calls borrow as declared. `cursor.next()?` needs a writable cursor
because `next` declares `mut self`. The ordinary call is `next(mut cursor)?`.
Both protect the cursor until the last use of the line.

Moving an owner is different: `(take input).lines()` transfers a named
stream, just like `lines(take input)`. The parentheses bind `take` to
the input, not the result. A fresh `stdin().lines()` needs no marker.

For dot lookup, a public operation declared with `self` in the type's defining
module is available through the receiver. Importing `Trip` suffices for
`trip.fits(group)`. Calling `fits(trip, group)` by name requires that name
in scope. Naming the stream in `stdin().lines()` doesn’t require a new
import: use `(take input).lines()`. The ordinary call `lines(take input)`
requires `lines` in scope. Don't search unrelated modules or let an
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
Binding that result to `step` names a result containing `Text`, so
moving it must be explicit. A wholly copyable result could supply a
copy to the same method. `step?` still consumes the original. The [spooler](spool.md) makes the same
distinction between matching a fresh submission and `match take outcome`.

Changing a read to a mutation can leave a writable caller unchanged.
That is the trade-off for keeping ordinary updates like `desk.charge(7)`
direct. A read-only caller or one still using an overlapping loan must
fail to check. Changing a borrow to a move requires an explicit transfer
of a named affine receiver, even on its last use.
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
| `better(a, b, before)` | The caller lends a comparison for this call. |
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

Combine independent requirements with `+`. A helper that moves a
reader to a worker needs `[S: LineSource + Send]`, not a new kind of
reader. A provider may publish both promises with `: LineSource + Send`.
Check every requirement; their order never resolves a collision.
Infer type arguments from supplied values and expected results, not
default expressions or a later specialization. Reject an unresolved
parameter. No inheritance or default implementations.

### Types chosen by a conformance

A caller chooses a type argument. A conforming type chooses an
associated type **once**. A map with owned text keys takes a borrowed
string for lookup, while the [booking desk](booking-service.md#give-a-request-an-identity)
looks up an integer. A second generic argument chosen at each call
would let the query choose a different interpretation of the same
stored key. Requiring the stored type would make a caller allocate
text just to test membership.

Declare a type requirement inside a trait as `type Query`. In the
type's defining module, supply it beside the ordinary operations,
for example `pub type Text.Query = Str`. Only a declared conformance
can introduce a member. Publish one definition for every requirement;
reject cycles, missing members and conflicting definitions. A public
definition must name a public type. Changing the definition changes
the public contract.

In `[K: Key]`, `K.Query` is a fixed but otherwise unknown type. Use
only its declared guarantees. Two requirements on the same parameter
with the same member name must agree on a single type. Never invert a
projection to guess `K`: `Str` needn't identify a unique key type.
Resolve the [map operation](names.md#one-lookup-contract-for-names-and-order-ids)
once and check the query against its expected type. Neither runtime
dispatch nor a conversion from `Str` to `Text` is involved.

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
| Call `step.map_error(tag)` | The result containing `Text` cannot be copied. Use `map_error(take step, tag)`; `step` is unavailable afterward. |
| Pass `read_line(mut input, line, ...)` | `read_line` replaces `line`. Pass `mut line`; the binding is already mutable. |
| Store `let pending = max_by(mut input, byte_len).map_error(.Scan)` | No destination enum is known here. Qualify the constructor as `Problem.Scan`. |
| Remove `map_error(.Scan)` in `report` | `?` found `QueryError`, but `report` returns `Problem`. Wrap the query error with `Problem.Scan` before propagating. |
| Extract `print(line)?` into an ordinary function with no result | The helper has no error return. Give it `-> Result[Unit, IoError]` and return `print(line)` directly. Put `?` at the call in `main`. |
| Make `a` mutable and replace it before printing | `selected.name` still reads a possible result of `shorter(a, b)`. Print before replacing `a`, or copy the name first and handle allocation failure. |
| Return a view of a local queue | The local dies when `better` returns. Return a place backed by `a` or `b`, or change the API to return an owner. |
| Pass `mut` before a closure literal | A literal has no named binding to borrow. Pass it directly. A named callback instead needs `twice(mut step)` for exclusive access. |
| Update `count` in a callback passed to a read-only parameter | The caller lends read access to the callback. Use an exclusive visitor if supported, or return the update to the caller. Adding `mut` only at the call cannot change the imported signature. |
| Return a captured fallback from the server callback | `from(r)` permits a loan of this request, not the fallback. Return an owned body or change the interface to pass an explicit source. |
| Save a scoped predicate in a returned filter | The predicate is available only during this call. Finish filtering here or store a rule value with explicit dependencies. Adding `shared` permits overlap, not retention. |

## Scope of the reference

The [review grammar](surface.lark) checks the examples, not the whole
language. It does not check name resolution, inference, borrowing,
arithmetic or foreign contracts. The [four boundaries](booking-review.md#where-the-language-stops)
are deliberate exclusions, not missing syntax. In particular, a type
that can only lend data during a visit does not acquire a resumable
cursor, and a scoped callback does not become a storable value.
