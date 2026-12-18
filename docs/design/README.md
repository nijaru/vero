# Vero, from a command to a service

Vero aims to make a small program easy to write and a growing one easy
to reason about. Start with ordinary values and functions. Ask about
storage when something must survive, about synchronization when work
overlaps, and about recovery when a failure changes what to do next.

**Design 10 is a paper baseline, not the installed language.** The
[review](#design-10-review) recommends revision before adoption.
Follow the booking example through a statement and a service, then
compare [storage and execution choices](#choose-where-the-work-happens).
For exact declarations, use the [reference programs](candidate.md).
For today's compiler, use the [guide](../guide/README.md).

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
connection, but doesn't hold the desk lock. A retry returns the original
count, even if later customers bought the remaining seats. This costs one record per admitted ID and doesn't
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
pub fn gain(v: F32, factor: F32) -> F32 {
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

The [display](live-frame.md#keep-displaying-after-a-rejected-update)
imports `gain` to fill an independent list or a reusable frame. Only the
latter needs a pool. To [dampen negative velocities](compute.md#change-the-calculation-once),
edit `gain` once. A hand-written pack multiply would miss the edit,
giving different answers for the same input in a lane and in the tail.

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

Read a call in three steps:

1. **What changes?** `book(mut trips, group)` can change the table.
   `audited(take reply)` consumes the reply. An unmarked named argument
   gives read access, not a promise of purity.
2. **What survives?** A receipt may borrow a city from the timetable.
   Moving that receipt doesn't save the city. A finished report owns its
   keys. A frame may still depend on a pool.
3. **What happens on failure?** `?` stops the current function, not the
   effects of earlier calls. A sale stands after a write failure. A
   replacement built before assignment leaves the old frame intact on
   refusal. An accepted device job may still be using its buffer.

The [pocket reference](candidate.md#pocket-reference) gives the forms
for these rules. The [diagnostics](candidate.md#diagnostics-the-candidate-owes-the-reader)
show what should happen when an edit breaks a contract.

## Design 10 review

**Keep Design 10 as the candidate. Don't adopt it as the language yet.**
The strongest result is that the booking command can grow into a
statement without changing the timetable. What changes is the lifetime
of a receipt. The service makes a different promise: a retry must get
the same decision. That requires storing decisions, not a new way to
call a function.

The [constitution](../constitution.md#judge-the-whole-edit) asks what
the author must write, what an importer can predict and what an edit
costs. These are the choices that matter most:

| Decision | What the simpler alternative buys | Why keep this proposal |
| --- | --- | --- |
| Return an owned result by default; lend when the caller needs the original | [Scoped consumers](without-views.md) avoid returned loans. | Changing how the [winning queue](candidate.md#what-did-the-caller-keep) is used needn't change the selector. Its socket can't be copied. |
| Publish recoverable failures as values | [Inferred errors](../comparisons.md#what-can-inferred-errors-preserve) reduce declarations. | The [command](candidate.md#when-the-caller-needs-to-recover) can report and stop without an enum. The library can distinguish failure before output from failure after a partial write. |
| Keep access explicit at named arguments | Inferring receiver access keeps chains short. | [Changing a read into a mutation](candidate.md#one-rule-for-the-first-argument) requires a visible caller edit. Chaining fresh values still works. |
| Scope callbacks to a call; store ordinary values | An escaping closure is shorter than a [named rule](lines.md#is-a-rule-value-enough). | A stored setting can own or borrow its data without giving every immediate predicate a capture or scheduling policy. |
| Separate a finished value from a reusable destination | One mutable API can serve both. | The [report command](lines.md) needs no partial state. The dashboard can still keep a preview on failure. |

The proposal isn't uniformly easier. A [Rust generic reader](../comparisons.md#can-the-filter-wait)
already expresses the owned reduction. [Python and Erlang](../comparisons.md#who-got-the-last-seat)
handled the same racing sales and retries with a lock and an owner
process respectively.
The case for Vero depends on making the **change** predictable: borrowing
a result instead of copying it, recovering after a partial write or
overlapping independent work without losing track of the owner.

### What survives a failed save?

The [warning command and panel](collections.md#keep-the-last-successful-display)
can share `save_name(mut rows, name)?`. The helper asks for a read,
makes independent text and transfers it straight into a list. No
`take` on the caller's name, no retained loan and no separate error
conversion for each allocation. Keep the inline expression for a
standalone command. Extract the helper when both clients need it.

| Client | Where the work becomes visible | If the second save fails |
| --- | --- | --- |
| Ordered warning command | First write, after the entire scan | Print nothing. A later writer error can still leave a prefix. |
| History panel | Swap in a completed snapshot | Keep the old display. On success the caller owns the old list. |
| [Booking statement](statement.md#keep-what-the-customer-asked-for) | Each successful booking, before saving its line | Deliver the first row. If the second sale stands, report `AfterSale(2)`; don't retry it. |

The first two clients can propagate failure immediately because the
unfinished list is private. The statement needs caller-owned rows
and a diagnostic that records the error without skipping output.
Always returning a finished list would lose the prefix. Always
requiring a mutable destination
would leave every panel responsible for protecting its old display.

Keep the distinction in the interfaces: `snapshot(lines)?` for a
finished value, `collect(mut input, mut trips, mut rows)` for progress
the caller must see. Neither requires a new rule about ownership,
implicit copying or rollback. The types alone don't say whether a
sale has happened. That's why the statement names that outcome.

The [booking screen](booking-service.md#show-one-attempt-to-the-buyer)
can use `exchange(order)?` because it keeps the order pending on a
contact error. The [spooler](spool.md#what-the-queue-controls-showed)
must match the outcome to recover the batch on refusal. Neither
`Err` nor ownership of another copy grants permission to retry.

### Do ordinary programs need returned loans?

Not for the first version of any of the three [reference programs](candidate.md).
A caller can swap buffers, supply a consumer or interpret a reply plan.
Keep returned loans for the edit where the caller needs the actual
endpoint or a new borrowed response body. Don't make them the default
for history. [Swift's statement](../comparisons.md#what-survives-a-failed-statement)
keeps a city more easily. An equally convenient default here must avoid
[pinning an unrelated buffer](../comparisons.md#how-much-input-does-a-saved-name-keep-alive)
or silently copying an arbitrary owner.

### What stays in a mutable argument?

The hardest cost to explain is a dependency that survives a call
even though the return value contains no reference:

```text
fn remember(mut rows: List[Receipt] from(sale), take sale: Receipt) -> Result[Unit, StorageError]
```

The list may keep a borrowed city even if recording fails. A helper
that only reorders rows needs no such permission. A caller storing
independent rows writes no annotation either way. [Replacing the list](retention.md#when-does-the-statement-release-the-timetable)
ends loans held only there; an imported mutation might not. Protecting
an entire private aggregate is safe but can reject unrelated edits.

### What would change the decision?

**Reuse the existing ownership analysis.** [Today's checker](../comparisons.md#can-todays-vero-checker-lend-the-match)
accepts a generic returning filter, releases the missed line and
protects a match, a borrowed error or a line written into a caller's
slot before failure. The paper design doesn't need a new loop checker.
It does need to account for [borrowed elements in owning collections](retention.md#what-an-importer-can-rely-on).
The current compiler excludes them. That leaves the ordinary owned
statement intact, but not its storage-saving alternative.

For the [same edit](../comparisons.md#can-a-tool-repair-a-loan-from-the-public-interface),
a person and a coding agent should see the same conflict, source and
later use. Two repairs can both compile and print different historical
values. Check the resulting behavior, not just the diagnostic.

**Recommendation:** keep the everyday rules. The [extraction check](../comparisons.md#can-a-removed-value-outlive-its-slot)
supports a bounded experiment with borrowed text in a list, not lifting
the storage restriction or starting migration. Keep the [stronger facilities](#which-capabilities-still-need-designs)
separate until their own contracts hold. The paper grammar and
[reference measurements](../comparisons.md) establish neither a sound
Vero checker nor a performance or usability advantage.

The sections below give the [text contract](#text-and-output),
[language rules](#what-belongs-in-the-language), [library responsibilities](#what-belongs-outside-the-core)
and [qualification cases](#same-work-same-observations). Earlier sketches
are [design history](#reading-the-sketches), not additional rules.

For [collections](collections.md), the source matters as much as the
destination. A stream that overwrites its line needs an independent
name for each saved match. A stable batch can instead lend names.
The list owns the slots in either design. For [saved history](collections.md#keep-the-last-successful-display),
collect owned names directly unless the display also needs to keep
the original document. Moving a list of views doesn't copy the names.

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

Both operations take one [renderable input](reader.md#forward-plain-and-formatted-output).
An [ordinary trait](formatting.md#prepare-once-then-write-data) supplies
plain bytes or a borrowed sequence of text and integer pieces. A custom
input can run code when preparing that description, not while the
writer renders it. A write can fail with `IoError` after a prefix.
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

The [same tracing edit](archive.md#what-can-the-two-exits-share)
shows where the analogy ends. After a failed audit, the provider must
regain control to release the updated entry. After a match, the decoder
may release resources but must not advance. Give tracing helpers the
total or the match flag, not the operation that controls progress.

## Which capabilities still need designs?

The [four gates](../roadmap.md#language-design-review) are requirements
for the behavior we offer. They don't require four new language features.
For each one, first ask what breaks **without** the proposed facility.
Then ask what the checker must reject **even without it**.

### 1. Refill a reader

Keep [pull iteration](iteration.md#search-twice-without-losing-the-next-record).
A caller can save the match and ask for the following line. A cursor
can also lend the match instead of copying it. **Core requirement:**
distinguish the path returning a live line from the path discarding it
and advancing. A saved read must block refill, including through a
wrapper. Treating both paths as live rejects the [generic filter](lines.md#pass-the-filtered-input-to-another-consumer);
ending both loans permits a stale read. Neither is an acceptable default.

What we lose without suspension is the ability to put an arbitrary
push producer behind that same consumer-controlled loop. The
[archive](archive.md#what-can-the-two-exits-share) can still offer a
cooperative first-match operation, but it consumes the source and
promises no resume position. Don't advertise a general adapter until
abandonment can run cleanup without advancing, even through an imported
helper. A later read can replace success with a checksum error without
violating memory safety.

### 2. Edit a map entry

Keep the [scoped visit](names.md#trace-a-failed-update-without-retrying-it)
for optional access. On failure after the increment, observe 7, end the
child access, release the entry, then record the attempt. **Core
requirement:** preserve completed writes and the outgoing error, exclude
overlapping parent access and reject an error that carries the temporary
entry. The provider can order cleanup by saving the outcome before
returning. The type doesn't prove that it did.

What we lose is a caller-written block that can treat an imported
projection as a required place and exit directly from the enclosing
function. A skipped visit can leave 6 in the table without violating
the callback type. If we offer that place, check exactly one yield on
each successful path and the order of cleanup on early exit. Don't
turn every optional visitor into a mandatory one.

### 3. Run work on disjoint state

Keep [joined work](compute.md#when-refusal-matters-charge-and-record-an-attempt).
The ledger module can lend the balance and event count separately and
share the limit. **Core requirement:** account for the read of the
limit even through a helper, reject a conflicting write and keep the
loans until admitted work drains. A refusal of the second job doesn't
undo the first. The runtime must actually drain before returning;
checking the arguments alone cannot establish that.

A whole-ledger interface can safely reject independent work it cannot
see. Splitting inside the module restores concurrency but takes the
choice of split away from its clients. Joining before a helper returns
also loses overlap with subsequent [caller-thread layout](registration.md#let-the-printer-decide-what-happens-between-start-and-wait).
For that interface, keep group registration experimental. A scoped
callback cannot be forwarded into longer-lived work. The group's
identity and every captured dependency must survive forwarding,
refusal and abandonment. If the interface can't express that, reject
the forwarding call rather than shortening the loan to the handle.

### 4. Finish device work

An owned submission and [retirement](compute.md#who-can-recycle-the-buffer)
can prevent early host reuse. **Core requirement:** transfer really
removes the caller's access, including through aliases. **Device
requirement:** the runtime keeps storage through the last dependent
pass, not just until cancellation or ticket disposal. Returning owners
on pre-admission refusal is different from recovering them after work
has started.

Restricting execution to checked library kernels would cost users
custom [tiled transposes](transpose.md) and reusable collective helpers.
It would not make an unchecked kernel safe. Before admitting custom
kernels, check coverage, disjoint access and uniform participation
across imports. Reject a changed group shape that collides at the old
stride and an edge lane skipping a rendezvous. Neither host ownership
nor waiting longer fixes a race within a launch. Keep these checks
specific to device code.

The [working grammar](surface.lark) covers the reviewed syntax. Separate
overlays retain [direct calls](direct.lark), [result-valued loops](iteration.lark),
[registration](registration.lark), [inherited sources](inherited.lark)
and [collective helpers](transpose.lark) for comparison. An overlay can
test a spelling, not a semantic rule. For example, recognizing the type
name `Result[Counts]` doesn't grant a function inferred errors.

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
