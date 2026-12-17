# Which Vero would you want to change?

The [constitution](../constitution.md) asks for complexity proportional to
the problem. Start with [a departure board](trips.md) for a first look at
records, loops and a small library. Then read [the working candidate](candidate.md) and its
three programs and try the [callback edits](reader.md)
before comparing earlier drafts. For lower-level work, choose [where a frame lives](storage.md) or follow [one velocity
transform](compute.md) from a collection operation to explicit CPU lanes,
worker partitions and GPU transfers. [Matrix transpose](transpose.md) adds
cooperation between lanes and partial tiles. These are paper languages, not compiler examples.
Use the [guide](../guide/README.md) for runnable Vero.

For a test of coherence, compare [extracting a scan](first-success.md)
with [changing how a counter groups names](names.md). A choice that lasts
one call belongs at that call. A choice that must stay consistent across
calls belongs to the value that lives through them. Neither edit should
change how callers borrow input, request mutation or propagate errors.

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

Read one candidate at a time: a programmer should be able
to learn one set of rules and use it in all three programs. Then compare
one program across languages. None of these sketches settles the full
language. In particular, sharing, fallible allocation and generic effects
must survive harder edits before any claim about simplicity or cost.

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

**Keep the candidate for review. Do not treat it as a complete language.**
The same distinction recurs in each program: a call can finish while
someone still needs the storage. The simplest caller should pay attention
to that distinction only when it keeps something.

| Job | First useful version | Maintenance edit | What the interface must reveal |
| --- | --- | --- | --- |
| [Filter](candidate.md#a-command-that-reports-the-longest-warning) | Select the first maximum by byte length. | Supply the buffers, then switch to a visiting decoder. | A boolean frees the input for reuse. A winning visit needs a copy before return, which can fail independently of decoding. |
| [Selector](candidate.md#what-did-the-caller-keep) | Print the selected name without moving a queue. | Replace a possible winner before printing. | A view protects both candidates. Copy just the name before replacement; this cannot preserve an endpoint. |
| [Service](candidate.md#a-service-that-records-a-decision-before-writing) | Borrow the path, audit, then write. | Normalize into local storage before forwarding. | Returning a response can outlive the local request. Detaching the body can fail after audit. An absent response is not permission to replay. |
| [Spooler](spool.md) | Transfer one batch. | Stop while awaiting confirmation. | Only a settled outcome can return the batch. A returned owner permits reuse but does not decide whether reuse is appropriate. |

Two gaps surfaced when reading the calls against the declarations. The
filter used `Str` operations on `Text` without saying whether they copy.
The service described the successful response's lifetime but left the
error reporter implicit. The [interface sheet](reader.md#interfaces-for-the-edits)
now spells out both contracts. Try its [maintenance checks](reader.md#maintenance-checks)
before reading the [answers](callback-edits.md#maintenance-checks).

The [combined reporting edit](../comparisons.md#when-is-immediate-reporting-too-late)
also exposed a limit to the second repair. Keeping a request alive through
reporting helps only when that request owns the borrowed bytes. A handler's
normalized buffer may already be gone. Keep both contracts in the exercise
and ask readers to distinguish the two owners.

The [entry point](candidate.md#a-command-that-reports-the-longest-warning)
now reports failure by default at an explicit `?`. Supplying buffers does
not force the programmer to design an error type. Conversely, the
[recoverable operation](candidate.md#when-the-caller-needs-to-recover)
keeps the high-level scan. These are separate choices.

The hardest part to learn may be extraction. Naming a fresh result can
require a transfer marker, storing a mapped error can require the enum
name, and extracting a callback can require a source list. Each has a
reason, but a reader faces them together. Test that combination before
adding more shorthand. If readers cannot predict the changes from the
signatures, revisit the rules rather than expanding the answer key.

This is a desk review. It does not establish learnability, checker quality
or runtime cost. The programs do not exercise the full
[cross-module review](../roadmap.md#language-design-review), especially
yielded mutation, regional work and device completion.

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
