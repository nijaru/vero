# Vero, from a command to a service

Vero aims to make a small program easy to write and a growing one easy
to reason about. Start with ordinary values and functions. Ask about
storage when something must survive, about synchronization when work
overlaps, and about recovery when a failure changes what to do next.

**Design 10 is a paper baseline, not the installed language.** The
[review](#design-10-review) recommends revision before adoption. The
[active comparison](../roadmap.md#active-sprint--days) asks when ordinary
callers need returned loans rather than owned values. For today's
compiler use the [guide](../guide/README.md).

## Sell two groups of tickets

```text
// main
import timetable.{Trip, book}
import std.io.write_line

fn main() {
    var trips = [Trip("Oslo", 0), Trip("Lima", 3), Trip("Porto", 4)]
    for group in [2, 1] {
        match book(mut trips, group) {
            InvalidGroup => write_line("Invalid group")?
            NoFit => write_line("No fit")?
            Booked(sale) => write_line(f"{sale.city}: {sale.left} left")?
        }
    }
}
```

This prints `Lima: 1 left` and then `Lima: 0 left`. The timetable changes
in place. The loop reads each group size. The match has to handle every
answer. A failed write stops the command with a diagnostic and an
unsuccessful exit. It doesn't undo the sale.

Here is the imported module, including the storage decision:

```text
// timetable
pub struct Trip { city: Text, seats: Int }
pub struct Receipt { city: Str, left: Int }
pub enum Booking { InvalidGroup, NoFit, Booked(Receipt) }

pub fn book(mut trips: [Trip], group: Int) -> Booking from(trips) {
    if group < 1 { return .InvalidGroup }
    for trip in mut trips {
        if trip.seats >= group {
            trip.seats -= group
            return .Booked(Receipt(trip.city.view(), trip.seats))
        }
    }
    .NoFit
}
```

`Text` owns a city name. `Str` reads bytes stored elsewhere. The receipt
copies the count but borrows the name. `from(trips)` tells the caller
where those bytes can live. The first receipt's last use is inside the
match, so the next booking can change the timetable. Move the print
below the second sale and the checker must point to the conflicting
booking and the later use. [Save the city](trips.md#save-before-booking-again)
if it needs to survive.

The scope of the promise matters. The implementation only changes a
count, but the public operation may replace an entry. A caller shouldn't
have to read that implementation to know whether keeping a receipt is safe.

## Keep a day's statement

Now requests come from a file. Print the good prefix even if a later
request is malformed. The timetable module doesn't change. Here's the
new entry point from the [complete command](statement.md):

```text
fn main() {
    var trips = [Trip("Oslo", 0), Trip("Lima", 3), Trip("Porto", 4)]
    var rows: List[Text] = List()
    var input = stdin().lines()
    if let Err(problem) = collect(mut input, mut trips, mut rows) {
        report(problem)
    }
    for row in rows {
        write_line(row)?
    }
}
```

`collect` books each request, builds an independent line with
`text(f"{sale.city}: {sale.left} left")?` and appends it. The list
stores text, not borrowed receipts. Memory now grows with the statement.
If storage fails after a sale, the caller must know that sale stands.
`report` records a failure without returning yet. A later failed write
is a second error, not a replacement for the first.

Contrast the [warning report](lines.md). Its command prints **nothing**
on bad input. It asks for a finished value:
`print_rows(summarize(stdin().lines())?)?`. Only the dashboard needs
a partial table. It calls `accumulate` with its own destination, reads
`Err(Format(reason))` to recover a preview, then uses `scan?` on the
remaining paths. A new error passes through unchanged.

**Keep** ordinary functions, explicit access at calls and one result
type. **Revise** the default library interface: return the useful value
first. Offer a writable destination when the caller needs partial work
or storage reuse. Let patterns inspect nested variants and let `?`
consume a saved result just as it consumes a fresh one. **Reject**
automatic error conversion and implicit copying to make a loan escape.

This doesn't mean every function returns an owner. The
[selector](candidate.md#a-library-that-selects-without-copying) returns
a view because neither queue belongs to it. The [audit wrapper](candidate.md#a-service-that-records-a-decision-before-writing)
takes the reply itself: `local(|req| audited(echo(req)))?`. Only the
server decides when to invoke application code. To [record every reply](callback-edits.md#record-every-reply),
put that composition in the gateway. The application then just calls
`recorded(route)?`, even when the route has several exits.

## Let two customers compete

The [service](booking-service.md) sells one advertised departure. Its
new problem isn't a faster search. A customer can lose a reply after
the sale and try again. This is the server's entry point:

```text
fn main() {
    let desk = Mutex(Desk(seats: 1))
    serve_orders(|order| {
        let reply = with_lock(desk, |state| book(mut state, order))
        render(reply)
    })?
}
```

The service changes the operation deliberately. `sales.book` takes a
request ID and group size and returns a small independent decision.
It looks for a prior decision, then records a new one **before** committing
the count. A refusal to record changes nothing. The server releases the
lock before formatting or sending. A slow writer still occupies a
connection, but doesn't hold the desk lock. A retry returns the original count, even if later customers bought
the remaining seats. This costs one record per admitted ID and doesn't
survive a restart.

The public [constructor](construction.md) takes initial seats, not a
retry table. The server chooses synchronization. A local caller can still
use `var desk = Desk(seats: 1)`. Neither caller builds a scheduler.

## Choose where the work happens

Start with `let faster = speeds.map(|v| v * 1.5)?`. This keeps the
original column. If a library needs several execution modes, keep the
arithmetic in one place and change who supplies the storage:

```text
// motion
fn gain(v: F32, factor: F32) -> F32 {
    v * factor
}

pub fn scaled(speeds: [F32], factor: F32) -> Result[List[F32], StorageError] {
    speeds.map(|v| gain(v, factor))
}
```

```text
// motion
fn amplify(mut sample: F32, factor: F32) {
    sample = gain(sample, factor)
}

pub fn scale(mut speeds: [F32], factor: F32) {
    for v in mut speeds {
        amplify(mut v, factor)
    }
}
```

The caller changes `let faster = scaled(speeds, 1.5)?` to
`scale(mut speeds, 1.5)` only if overwriting the input is acceptable.
The allocation and its failure disappear together. A later read that
needs the original values makes that edit wrong even if it compiles.

[Parallel chunks](compute.md#5-use-more-cpu-workers) call the same
`scale` on disjoint regions and join before returning. A [device](compute.md#6-put-the-work-on-a-gpu)
runs the same `amplify` on each sample. Only the device wrapper has to
upload, launch and download. It publishes the host result on success;
a failed kernel can still damage its private device buffer. A [job](compute.md#when-the-host-has-other-work)
enters the interface only if the caller wants to overlap work.

## What stays the same?

| Question | Rule | Check it outside the booking program |
| --- | --- | --- |
| What can this call do to my variable? | Read by default. At calls mark a named exclusive loan with `mut` and a transfer with `take`. A dot supplies an unmarked first argument. A fresh value needs no marker. | [Refill a line](candidate.md#one-rule-for-the-first-argument) or [hand off a job](spool.md). |
| What will still be usable? | Copy scalar values, not arbitrary owners. A view preserves its dependencies even when moved inside an enum. A new result loan names its possible sources. | [Choose a live queue](candidate.md#what-did-the-caller-keep) rather than copying its name. |
| What if the operation failed? | Inspect an ordinary result or consume it with `?` to propagate the same error. `map_error` converts it explicitly. Check completion separately from destruction. | [Keep a receipt and a close error](completion.md). |
| How do I share an algorithm? | Pass a function for one choice. Use a static trait for operations a type supplies across libraries. Check a generic body against its bounds. | [Use the same reader twice](lines.md#what-the-libraries-promise). |
| Can two calls overlap? | Ordinary callbacks stay within the accepting call. `shared fn` permits overlap until drain. `Send` checks handoff; `Share` checks concurrent reads. | [Discover more jobs](tasks.md) without letting a worker outlive its input. |
| When do I pay for storage? | Start with an independent result. Reuse a destination or reserve a pool only when the application needs that control. | [Keep displaying a frame](live-frame.md). A pixel view depends on the frame, not merely the pool. |
| Where does computation run? | A loop doesn't request a device transfer. Choose parallelism or placement explicitly. Completion determines when host access resumes. | [Scale a column](compute.md) and [transpose a matrix](transpose.md). |

See the [pocket reference](candidate.md#pocket-reference) for declarations
and the [diagnostics](candidate.md#diagnostics-the-candidate-owes-the-reader)
for rejected edits.

## Text and output

One empty owner: `Text()`. One operation for independent text:
`text(source)?`. Read a `Text` as `Str` without copying, including at a
dot call. A literal in a `Text` position starts with static bytes. Later
growth or replacement must account for any storage it needs. There is
no implicit copy from a runtime `Str` into an owner.

**A snapshot keeps the selected text, not the source allocation.**
For `text(source)?`, retained dynamic storage must be bounded by the
selected byte length plus representation overhead, independently of
the input's length and spare capacity. Inline bytes, static literals and
sharing an already compact immutable owner can all satisfy that bound.
Sharing is only valid if the owner supports it without weakening the
result's transfer or mutation guarantees. An arbitrary `Str` doesn't
grant a retain operation. Budget for a copy when saving a view.

Moving an existing owner with `take` is different: it keeps the storage
as it stands. Neither operation promises to shrink a reusable buffer
in place.

| Input | `write_line(input)?` | `text(input)?` |
| --- | --- | --- |
| Plain text (`Str`, including a read of `Text`) | Write its bytes then LF. | Produce independent text without adding LF. |
| [Format literal](formatting.md) | Stream fixed pieces, borrowed bytes and copied integers, then LF. | Render the same pieces into independent storage without LF. |

`Format` in the [interface sheet](reader.md#interfaces-for-the-edits)
denotes the family of literal layouts in a read position, not a heap
object or a user-defined conversion hook. These two standard operations
accept both forms. A write can fail with `IoError` after a prefix.
Building or growing storage can fail with `StorageError`. Use
`replace(mut buffer, source)` when existing capacity matters. It leaves
the old content intact on refusal.

## What belongs in the language?

Keep a rule in the language when a separately compiled caller needs the
checker to enforce it. Leave decisions about what to do with a valid
value to the library or application.

A named place isn't a temporary just because it's at the end of a
chain. If `shorter(a, b)` lends a queue, `shorter(a, b).name` still
belongs to one of those queues. Read it or call `text` to keep its bytes.
Don't move it out through the loan. In contrast, `Mutex(Desk(seats: 1))`
can consume the fresh desk. Naming the desk first makes the transfer
explicit: `Mutex(take desk)`.

Allow ordinary copies of scalar values and transparent records and enums
of such values, like the request ID and count in an order. Copying a read view
copies a descriptor with the same dependency, not the data. A private
type doesn't gain a public copy promise just because its fields happen
to be small today. Never infer a deep copy, storage allocation or shared
ownership from an unmarked read.

A generic caller gets only the promises in its bounds. A callback
passed to an ordinary function can't be saved after that call. It can
lend from its parameters if its result says so. A `shared fn` can run
concurrently; it can't smuggle a view of a captured local back to a
caller. Use [the selector](candidate.md#a-library-that-selects-without-copying)
and [the reader](lines.md#what-the-libraries-promise) to distinguish a
caller-supplied choice from an operation a type must provide.

### When does a caller need a callback?

| Operation | Who chooses when to run the code? | What the wrapper must preserve |
| --- | --- | --- |
| `shorter(a, b)` | `better` asks the comparator about two candidates. | The comparator is local. Publish both possible sources of the selected queue, not the comparison function. |
| `summarize(mut input)` or `build(take stream)` | The caller asks for a value. No visitor. | Return an independent table or snapshot. Keep the vendor adapter inside the dashboard. |
| `audited(echo(req))` | The caller produces the reply before recording. | Transfer the body and preserve its existing backing. |
| `local(run)` | The server invokes the handler for admitted requests. | Preserve `shared fn`, per-request backing and drain. |

A shared function works in a sequential helper, not vice versa. Don't
infer overlap from today's slot count or the first caller's captures.
[Changing a private cache](callback-edits.md#cache-a-setting-behind-a-read)
can invalidate a public sharing promise without changing any call.

## What belongs outside the core?

| Owner | Responsibility | What the language still owes |
| --- | --- | --- |
| Standard library | Line readers, `max_by`, table updates, `map_error`, owned text and checked finalization | Preserve loans through containers and errors. Don't silently discard a result. Neither `?` nor destruction performs a checked flush. |
| Application | Admission limits, deadlines, retries, deduplication, whether to show partial work | Keep distinct outcomes representable. [Confirmation and close](completion.md) can both matter. [Combine failures](archive-report.md) only if success requires both operations. A test limit is not a default. |
| Concurrency library and runtime | Task admission, stopping, waiting, scheduling and resource retirement | Enforce disjoint access and checked `Send` versus `Share`. [Joined work](compute.md#when-refusal-matters-charge-and-record-an-attempt) must not return while workers can still use borrowed data. |
| Optional compute support | Buffer placement, device eligibility, launch checks and completion | A host function isn't automatically device-safe. [Device claims](compute.md#who-can-recycle-the-buffer) can outlive the observer. Keep workgroup participation out of host-only code. |

A library promise isn't necessarily a type guarantee. A scoped callback
can still be invoked twice. The [entry tests](../comparisons.md#does-an-entry-error-undo-a-write)
even show a consuming callable being skipped. The server owns the
single-write policy; the checker prevents an invalid loan, not a duplicate
audit. Likewise a [naming projection](names.md#give-the-provider-less-power)
can change its answer. Keep memory safety independent of its honesty.

## Which capabilities still need designs?

**Reject duplicate conventions.** Keep one propagation rule instead of
implicit throwing calls plus capture blocks. Don't silently wrap arbitrary
returns as success: [nested results](returning.md#where-to-stop-inferring)
can turn failure into success.

**Keep advanced workloads in scope.** A library solution to one program
doesn't settle every version of that problem. Resolve these edits during
the redesign, before freezing the corresponding language boundary.

| Capability | What works on paper | Deciding edit |
| --- | --- | --- |
| Structured concurrency | [Joined fields](compute.md#when-refusal-matters-charge-and-record-an-attempt), [dynamic jobs](tasks.md) and [borrowed operands](registration.md) | [Ordered search](ordered-report.md) joins before returning. Test a captured operation registered by a helper that returns **before** drain. |
| Mutable projections | [Scoped entry updates](names.md#when-a-write-survives-failure) | Forward a mandatory exclusive place with cleanup on early exit. A callback alone doesn't prove it ran. |
| Custom iteration | [Cursors](iteration.md) and [push-only archive search](archive.md) | End a suspended visit without resuming ordinary producer code during cleanup. |
| Storage control | [Held reports](lines.md#keep-the-first-report-during-the-next-refresh) transfer owned rows; [numeric scratch](storage.md) lends until reset. | A table of owners needs cleanup. Don't assume rewinding an arena runs destructors. |
| Low-level compute | [Device retirement](compute.md#who-can-recycle-the-buffer) and [tile exchange](transpose.md) | Express a kernel outside a known permutation. Protect neighboring reads and full-group participation across modules. |

The [numbered report](edit.md) illustrates a different kind of problem:
two callbacks need one counter. Changing the library interface works
without changing the language. The [safety distinctions](../roadmap.md#safety-decisions-for-the-candidate)
apply to both the baseline and its alternatives.

The [working grammar](surface.lark) covers the reviewed syntax. Separate
overlays retain [direct calls](direct.lark), [result-valued loops](iteration.lark),
[registration](registration.lark) and [collective helpers](transpose.lark) for comparison. An overlay can
test a spelling, not a semantic rule. For example, recognizing the type
name `Result[Counts]` doesn't grant a function inferred errors.

## Design 10 review

**Revise before adoption.** Keep the distinction between a read, an
exclusive loan and a transfer, one result convention, and explicit
ownership of expensive work. Drop the separate spellings for making
independent text, the parts-list printing API and a second name for
ordinary storage failure. Keep separate operations where they change
the cost or the guarantee: printing versus retaining, replacing versus
constructing, and releasing versus checking completion.

The strongest reason to try Vero is the continuity between the first
program and the constrained one. The same visible access rules describe
a line refill, a sale and a device buffer. That's a design goal, not a
claim of novelty or measured superiority. [Swift](../comparisons.md#what-survives-a-failed-statement)
still makes keeping a structured receipt easier. Python makes a formatted
string an ordinary value. Rust already checks many of the proposed
lifetime errors. The [frame measurements](../comparisons.md#does-reusing-slots-make-the-display-faster)
compare reference implementations, not Vero.

### Do ordinary programs need returned loans?

[Removing returned views](without-views.md) worked on paper for all
three original jobs. The difference appears when a caller changes.
Keep the comparison in one place rather than reopening it for each
new example.

| Job and edit | Return a loan | Without a returned loan |
| --- | --- | --- |
| [Filter](candidate.md#when-the-caller-wants-the-buffers): keep a warning across refill | Read with `next(mut input)?`; save the winner with `text(line)?` before the next read. | Fill a caller buffer and swap it with the winner. No winner copy if the decoder can fill either buffer. A scratch-only decoder needs a visit or a copy. |
| [Selector](candidate.md#a-library-that-selects-without-copying): print the original name after replacing a queue | Read `shorter(a, b).name`; save just that name before replacement. The selector doesn't change. | Let a consumer inspect the winner. To keep the name, the consumer must return an independent value or store one in caller state. Forwarding wrappers must support that escape. |
| [Service](candidate.md#a-service-that-records-a-decision-before-writing): write a request path after the handler returns | Moving the response preserves the path loan made by `echo`. Keep the request until the write ends. | An echo instruction works if the dispatcher pairs it with the right request. A new kind of borrowed body requires another instruction, independent storage or transfer of the request owner. |

**Retain returned loans as an option for reusable libraries.** They
let a caller choose what to keep without teaching the selector about
its consumers. They needn't be the default for history. Looking up the
winning queue again after replacement can type-check and print the
wrong name, just as [moving a ledger read](../comparisons.md#can-a-tool-repair-a-loan-from-the-public-interface)
changed which count it observed. The public source list explains the
loan, not which version the application needs.

[Immutable values](b.md) suggest a narrower alternative: give ordinary
text snapshot semantics without treating a queue's unique endpoint as
copyable. [The same names in different storage](../comparisons.md#how-much-input-does-a-saved-name-keep-alive)
favor sharing a prepared catalog entry but not a slice of a refill buffer.
Keep `Str` for reads and `Text` for owners. Don't introduce a separate
buffer type or make every text read acquire a shared owner.

That choice leaves a visible `text(name)?` when a borrowed name must
survive replacement. For a filter, pay only for a winner. For a queue,
save the name without retaining its endpoint. For the service, lend
the path through the write and snapshot it only for longer retention.
For [receipts](routes.md#keep-a-name-not-its-input-buffer), the library
can instead prepare names once and return an owner. If an entire
[report](lines.md#keep-the-first-report-during-the-next-refresh) already
owns its data, move that table. This can retain spare capacity, unlike
saving just a small piece of its text. The strongest case
against this split is an application dominated by immutable values:
a single value type could remove repeated saves. The remaining question
there is how much convenience it buys once construction failures and
cross-thread sharing are included.

### What stays in a mutable argument?

When a helper appends a receipt, the **list**, not the returned status,
may borrow the city. Put the source where the dependency survives:

```text
fn remember(mut rows: List[Receipt] from(sale), take sale: Receipt) -> Result[Unit, StorageError]
```

Call it as `remember(mut rows, take sale)`. The list may keep dependencies
the receipt already carries, even on error. A helper that merely reorders
old rows needs no source. Matching types alone [can't distinguish the
two operations](../comparisons.md#can-a-status-only-helper-retain-a-receipt).

The [two structured statements](retention.md) show the trade-off. Saving
the city needs no annotation in the application. Borrowing stable names lets a
library hide the split behind a session,
but those names must outlive the statement. For [renames and printing
after close](routes.md), return an owning receipt instead. A local
immutable name handle can keep the old spelling without copying city
bytes on every sale.

### What would change the decision?

- If an ordinary saved value routinely needs a second type, revisit text
  and receipt ownership before adding annotations to callers.
- If a signature can't explain what a helper retains on success and
  failure, revise the contract. Don't rely on specialization to discover
  whether a particular call was safe.
- If a simpler model handles the [captured fallback](callback-edits.md#is-rejecting-f-worth-it)
  and the collection edit safely, prefer it. A conservative rejection
  isn't evidence that the operation is inherently unsafe.
- Before claiming competitiveness, measure complete applications,
  diagnostics and rebuilds in an implementation. [Earlier comparisons](../comparisons.md)
  and the syntax grammar cannot do that.

## Same work, same observations

The numbers below fix the workloads for comparison. They are not required
arguments or library defaults. The [ordinary command](candidate.md#a-command-that-reports-the-longest-warning)
reads without a record cap. For the first comparison use `lines(limit: 65536)`
or the equivalent bounded `read_line` or `decoder` form.

### 1. CLI: retain the longest warning

Read UTF-8 lines from stdin through EOF. Exclude LF only. Count CR as a
byte. Accept a final line without LF. Reject invalid UTF-8 or more than
65,536 bytes in a line, even if the writer leaves the pipe open after the
first excess byte. Apply these checks to nonmatching lines too.
Keep the first longest line beginning with `WARN ` by **byte** length.
Print that entire line and LF, or nothing if there is no match. A late
input error must produce no stdout. Output failure must fail the command,
not retry. Bound retained input independently of file length.

```text
WARN a
INFO something much longer
WARN café
WARN abcde
```

Expected: `WARN café` and LF. The last two warnings tie in bytes. **Edit:**
replace the line source with a decoder that overwrites the same scratch
storage on every call. Can a programmer tell what preserves the winner?

**Validation cases:** feed an exact-limit warning followed by LF and a
short `INFO` record that overwrites the same scratch. The entire original
warning must survive. Separately, append an invalid record to a valid winner:
there must be no output. With stdout closed, a winner must cause output
failure and no match must still succeed.

### 2. Library: select one of two values

Export a generic `better` function. The caller supplies a strict comparison;
compare the right candidate against the left once. Keep the left on ties.
An imported client selects the shorter queue by depth and prints its name.
Both original queues must remain usable. **Edit:** replace the left queue
before printing the selected name. Does the program still mean the same
thing? What if the queue owns a nonduplicable socket?

**Validation cases:** on a tie, select the left queue and then change which
queue is active. Send one byte through the selection and check which peer
receives it. Test overwriting the owner separately from rebinding a pointer.
A failed comparison must not dispatch a byte. Try replacing a queue before
examining the result, then after extracting an independent error.

### 3. Service: echo one path per connection

Serve HTTP/1.1 on loopback for 30 seconds. Return status 200 and the exact
request path bytes, without the query, for a valid GET. A handler returns
before the server writes the response. Assume the parser normally reuses
request storage. The path must still be valid at write time.

Limit accepted connections to two, including those pending dispatch or
closing. No keep-alive, upgrades or request bodies. Reject headers over
8 KiB. Each connection gets five seconds from acceptance through writing,
subject to the earlier server deadline. A bad client or connection failure
ends that connection only. Listener or worker admission failure stops the
server with an error. Normal expiry stops admission and requests cancellation.
In both cases drain and close before returning. There is no guarantee that
cleanup finishes at the deadline or that a successful write was processed.

**Edit:** stall two clients, then expire the server while it waits for
capacity. Separately refuse dispatch after acceptance. Who closes the
socket? Can a third connection slip through before cleanup finishes?

## Reading the sketches

| Design history | What carries information across a call? |
| --- | --- |
| [A · Small core](a.md) | Plain values, explicit results, scoped library operations |
| [B · Immutable values](b.md) | Persistent values, inferred effects, structured expressions |
| [C · Explicit access](c.md) | Owned storage, temporary access and published dependencies |
| [Design 1](synthesis.md) | Combine the three models and test selections that outlive a call |
| [Remove returned views](without-views.md) | Caller buffers, scoped consumers and reply plans |
| [Design 2](design-2.md) | Borrow parameters by default, name the sources of a returned view |
| [Compare failure models](failure.md) | Distinguish identical errors at different stages |
| [Design 3](design-3.md) | Preserve error origin and existing loans through ordinary result values |
| [Design 4](design-4.md) | Share traversal without forcing plain predicates to invent errors |
| [Design 5](design-5.md) | Distinguish retained cursor storage from a temporary visit |
| [Design 6](design-6.md) | Read the same call, access and failure rules across all three programs |
| [Callback edits](callback-edits.md) | Predict what a wrapper can invoke, mutate, return or retain |
| Design 7 | Check the consolidated programs against one [review grammar](surface.lark) |
| Design 8 | Apply one access rule to receivers and ordinary arguments |
| Design 9 | Keep stage names explicit without repeating the destination enum |
| [Design 10](candidate.md) | Distinguish transferring a view from borrowing its local binding |

The consolidated candidate uses a file per block. Earlier explorations and
edit exercises also include fragments. `std` names
are proposed library primitives, not existing dependencies. Their contracts
above hold even when the spelling differs. Assume checked arithmetic, UTF-8
text, lexical cleanup on ordinary exits and nonzero CLI exit on unhandled
failure. An application may report failure on stderr. No candidate gets
credit for omitted work: distinguish source obligations, library obligations
and costs that still need measurement.

The [earlier cases](cases.md) are a bank of edits, not a queue. Bring one
back when it separates alternatives. The [roadmap](../roadmap.md#current-priorities)
tracks the active design question.
