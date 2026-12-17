# The proposed Vero core

**Keep Design 10 as the working design. Revise it before adoption.**
The [departure board](trips.md) shows what a first program should look
like. The [three complete programs](candidate.md) show what changes when
a command grows into a library or service. These are paper programs.
Use the [guide](../guide/README.md) for the compiler available today.

A programmer counting warnings should have to decide which records to
count. They shouldn't have to choose buffer capacity, a scheduler or
a lifetime for every line. The harder question comes later: can a
dashboard keep the first ten good records when the eleventh is bad?
The [same report](lines.md) supports both clients. Only the client
that keeps partial work needs to decide which failures permit a preview.

To judge the proposal, follow [one booking through a day of sales](trips.md#the-counter-on-a-busy-day).
Can the first command print a useful receipt without copying the timetable?
The [saved statement](statement.md) keeps that operation but exposes
the cost of retaining a result and reporting two failures. [Formatting](formatting.md)
now uses one sentence for both destinations. When [two customers race](booking-service.md),
the decision must survive even a lost confirmation. The [roadmap](../roadmap.md#current-priorities)
sets the order of work. The open questions below are not a sequence of assignments.

[Construction](construction.md) tests the same edit from the caller's
side: adding a private retry table shouldn't change `Desk(seats: 1)`.
The [live display](live-frame.md) tests the opposite pressure: when
does a caller need to know exactly how storage gets reused?

## What belongs in the language?

Keep a rule in the language when a separately compiled caller needs the
checker to enforce it. Leave decisions about what to do with a valid
value to the library or application.

| Keep in the core | Why not use the simpler alternative? |
| --- | --- |
| Values, records, enums, ordinary functions, modules and local inference | [Booking](trips.md#when-the-counter-needs-an-answer) can start with a boolean. Once the caller must distinguish an invalid request, no fit and success, exhaustive matching catches a missing decision. |
| Read by default, `mut` for exclusive use and `take` for transfer | [Updating a trip](trips.md) must change the live entry, not a copy. A [submitted batch](spool.md) must not remain usable just because the call failed. A mutable binding alone says neither. |
| Last-use checking, `view` and declared `from` sources | [Choosing a queue](candidate.md#a-library-that-selects-without-copying) must preserve its identity. A copy of its name isn't a queue. A callback-only selector forces the rest of the operation inside the callback. |
| Ordinary results, exhaustive handling and explicit `?` | [The command and dashboard](lines.md) can stop or inspect the same call. An implicit exit can skip [checked close](completion.md). No second throwing convention. |
| Generic functions, scoped callbacks and small static traits | [One search](first-success.md) can take a function. [Two independent libraries](lines.md#what-the-libraries-promise) shouldn't require callers to pair every reader with its operation, and a table can't store a borrowed callback as its [identity policy](names.md#store-the-policy-not-a-callback). |
| A distinction between a borrowed callback and one safe for overlapping calls | The [server](candidate.md#which-calls-may-overlap) must reject a private unsynchronized cache. Read access alone can't guarantee safety. Only concurrent APIs need the checked sharing and handoff promises. |

Ordinary `for` reads entries. `for item in mut items` lends each one
exclusively. Fallible cursors use [an explicit read](iteration.md).
A named place needs an access marker when lent exclusively or transferred;
a fresh expression doesn't. Dot calls supply an unmarked first argument.
These rules cost a few characters at a mutation and can change the spelling
when a chain is split. They let a reader see where a named owner is lost
or exposed to a write without opening another file.

## What belongs outside the core?

| Owner | Responsibility | What the language still owes |
| --- | --- | --- |
| Standard library | Line readers, `max_by`, table updates, `map_error`, owned text and checked finalization | Preserve loans through containers and errors. Don't silently discard a result. Neither `?` nor destruction performs a checked flush. |
| Application | Admission limits, deadlines, retries, deduplication, whether to show partial work | Keep distinct outcomes representable. [Confirmation and close](completion.md) can both matter. A test limit is not a default. |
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
| Structured concurrency | [Joined fields](compute.md#when-refusal-matters-charge-and-record-an-attempt), [dynamic jobs](tasks.md) and [borrowed operands](registration.md) | Forward a capturing operation through a helper. Check the environment's duration independently of the operands. |
| Mutable projections | [Scoped entry updates](names.md#when-a-write-survives-failure) | Forward a mandatory exclusive place with cleanup on early exit. A callback alone doesn't prove it ran. |
| Custom iteration | [Cursors and temporary visits](iteration.md) | Stop a push-only producer through a helper without collecting its stream or swallowing the exit. |
| Storage control | [Bounded storage](storage.md) with [resource owners](owners.md) | Keep a result past reset. Decide which layouts can lend and which must transfer an owner. |
| Low-level compute | [Device retirement](compute.md#who-can-recycle-the-buffer) and [tile exchange](transpose.md) | Express a kernel outside a known permutation. Protect neighboring reads and full-group participation across modules. |

The [safety decisions](../roadmap.md#safety-decisions-for-the-candidate)
record evidence and limits, not a feature cut.

The [working grammar](surface.lark) covers the reviewed syntax. Separate
overlays retain [direct calls](direct.lark), [result-valued loops](iteration.lark)
and [collective helpers](transpose.lark) for comparison. An overlay can
test a spelling, not a semantic rule. For example, recognizing the type
name `Result[Counts]` doesn't grant a function inferred errors.

## What makes code reusable?

[Pass a function or name a trait](candidate.md#when-a-generic-needs-a-trait).
The caller chooses how to compare two queues. A reader provides one
operation to two libraries. A table owns its naming policy across calls.
Only the latter two use a bound.

## Which failures should reach the caller?

The working design uses [one return convention](direct.md#decision-one-return-convention).
A call returns a value. Add `?` to stop on failure. Keep the value to
recover here. The command and dashboard use the same counter, but only
the dashboard displays partial results. At the [print desk](dispatch.md)
the queue returns the job only when it knows handoff never happened.

## What if calls just returned values?

[Direct calls](direct.md) challenge the need for both per-call `?` and
explicit receiver mutation. Compare the first command with the same model
after a consuming submission has to be stored. This is a competing
language, not another way to spell each operation in the working design.
Its [grammar overlay](direct.lark) is checked separately. Then [make
close fail after acknowledgement](completion.md). The same client must
keep the receipt and the close failure in either model.

## Read the whole counter first

[One report, two applications](lines.md) is the working example. The
command prints only after a successful scan. The dashboard can show an
incomplete report without weakening the command. The [earlier return
experiment](returning.md) separately tests a shorter success path.

## What changes when a command grows a helper?

[Extract the warning scan](propagation.md) without naming every error.
This alternative keeps `?` at fallible calls and infers only a private
result's error type. Compare it with the public version when a caller
must distinguish input failure from partial output. It doesn't depend
on changing iteration.

## Can one loop cover streaming input?

[Change the reader, keep the application](iteration.md) uses the same
`while let` loop for plain text and gzip. The caller decides when to
read again. To [share one report](iteration.md#share-the-report-not-the-reader),
pass the reader's `next` operation. When a second library also needs it,
[compare a named constraint](lines.md) with repeating that argument.
[Searching twice](iteration.md#search-twice-without-losing-the-next-record)
shows when a match can borrow the cursor. A callback-only decoder keeps
its explicit visitor: the visitor's type cannot guarantee an immediate stop.

## Follow one operation through an edit

| Start here | Change only when needed | What should stay the same |
| --- | --- | --- |
| [Pick a line](candidate.md#a-command-that-reports-the-longest-warning) with `lines().max_by(byte_len)` | Add `where:` to restrict candidates, or [borrow one line at a time](names.md) to count groups. | One input pass. No caller buffer unless the caller asks to manage it. |
| [Pass a literal](first-success.md) | Give the callback a name and lend it with `mut` if the library needs exclusive access. | The body has exactly the same capture and escape restrictions. |
| [Select two winners](candidate.md#what-moves-when-the-winner-is-a-view) | Name the intermediate views for inspection, then transfer them with `take`. | No queue copy or change to the result's backing. |
| [Match a booking](trips.md#when-the-counter-needs-an-answer) | [Match a submission](spool.md) that returns a resource. | The scrutinee determines the variant names. Only a named owner needs an explicit transfer. |
| [Run a local handler](candidate.md#a-service-that-records-a-decision-before-writing) | Inspect or change the [test fixture](callback-edits.md#extract-the-server-policy). | The wrapper must still publish overlap and response lifetime. |
| [Scale samples](compute.md) | Supply a chunk or group size after measuring. Use [explicit tiles](transpose.md) only when lanes exchange data. | Choosing the execution device doesn't require choosing its launch geometry. |

The most awkward remaining edit is [switching to a visit-only decoder](callback-edits.md#repairs-for-the-three-programs).
Its nested result distinguishes the reader failing from the visitor failing.
Don't make an ordinary cursor user unpack both. Another cost is that
[naming an intermediate](candidate.md#one-rule-for-the-first-argument)
can change a dot call into an ordinary call. Keep that distinction visible
where the name would otherwise appear usable after a move.

## Design 10 review

**Decision: retain the access and failure model, not every proposed API.**
The [constitution](../constitution.md) asks what the simpler version loses
once somebody changes the program. These edits are the strongest cases
for the proposed core.

| Job | First useful version | Maintenance edit | What the interface must reveal |
| --- | --- | --- | --- |
| [Filter](candidate.md#a-command-that-reports-the-longest-warning) | Select the first maximum by byte length. | Supply the buffers, then switch to a visiting decoder. | A boolean frees the input for reuse. A winning visit needs a copy before return, which can fail independently of decoding. |
| [Selector](candidate.md#what-did-the-caller-keep) | Print the selected name without moving a queue. | Replace a possible winner before printing. | A view protects both candidates. Copy just the name before replacement; this cannot preserve an endpoint. |
| [Service](candidate.md#a-service-that-records-a-decision-before-writing) | Borrow the path, audit, then write. | Normalize into local storage before forwarding. | Returning a response can outlive the local request. Detaching the body can fail after audit. An absent response is not permission to replay. |
| [Spooler](spool.md) | Transfer one batch. | Stop while awaiting confirmation. | Only a settled outcome can return the batch. A returned owner permits reuse but does not decide whether reuse is appropriate. |

### What would change the decision?

- **Ordinary code pays too much.** The [receipt](trips.md#print-before-the-next-sale)
  prints borrowed text and a number. If saving the same line for later
  requires a second formatting convention, an error hierarchy, hand-managed
  temporary buffers or pervasive ownership annotations, revise the text
  and output APIs before accepting this as an everyday language.
- **A helper changes the answer.** A named intermediate can require
  `take`, a mapped error can need a qualified constructor and a callback
  can need a source list. Keep those costs only where they reveal a
  change in access or resolve a real ambiguity. The [captured fallback](callback-edits.md#is-rejecting-f-worth-it)
  is a known conservative rejection, not evidence that all such programs
  are unsafe. A simpler sound rule that survives extraction would win.
- **A public contract hides an obligation.** A [normalized request](../comparisons.md#when-is-immediate-reporting-too-late)
  can die before its diagnostic is printed. A [worker](../comparisons.md#when-can-the-parent-reuse-a-ledger)
  can finish a write after cancellation. If these cases require looking
  into an imported body to recover safety, revise the contract or narrow
  the supported operation.
- **The implementation can't afford the model.** The [reference controls](../comparisons.md)
  test specific mechanisms in other languages. They don't establish
  Vero's diagnostics, compilation latency, allocation behavior or
  throughput. The grammar isn't a borrow checker. No compiler migration
  or specification change follows from this recommendation.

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
