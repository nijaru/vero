# What if ordinary calls just returned values?

A competing design for the [same counter](returning.md), not a new mode
to add to Design 10. Two choices are on trial: checking failures at the
function boundary instead of at every call, and letting a mutable receiver
supply exclusive access. Neither choice requires the other.

## The whole command

```text
import std.io.stdin
import warnings.service_name
import tally.{Counts, print_rows}

fn collect() -> Counts throws {
    var counts = Counts.new()
    for line in stdin().lines() {
        if let Some(name) = service_name(line) {
            counts.record(name)
        }
    }
    counts
}

fn main() {
    let counts = collect()
    print_rows(counts)
}
```

Read one line, parse it, update the table. `None` means a valid record
that isn't a warning. A malformed warning is a failure, not `None`. The
parser borrows the name from the current line. The table copies it only
on first insertion. There is no list of lines or intermediate collection
of optional names. An empty input produces an empty report.

A read, parse or count failure stops the loop, releases the source and
discards the partial table. Only a completed scan reaches `print_rows`.
An output failure may leave a prefix. `main` reports the failure once;
it doesn't retry. As in the [streaming loop](iteration.md), a producer
must respect early exit. Removing the trailing `?` doesn't establish that
property for arbitrary callbacks.

There are no `?` sites, success wrappers or implicit conversions from
`Counts` into a result here. `collect` returns an owner on success.
`throws` says it can also fail. The price is that the source no longer
shows which calls can end the function.

## Make the state and failure contracts public

Now the caller wants to keep partial counts and reuse its existing
cursor. Use a public helper rather than exporting an inferred error set.
Here `throws A, B, C` lists the closed alternatives. These are proposed
signatures, not a class hierarchy or a requirement to allocate exceptions.

```text
// report
import std.io.{Lines, ReadError}
import warnings.{service_name, ParseError}
import tally.{Counts, Problem}

pub fn accumulate(mut input: Lines, mut counts: Counts)
    -> Unit throws ReadError, ParseError, Problem {
    while let Some(line) = input.next() {
        if let Some(name) = service_name(line) {
            counts.record(name)
        }
    }
}
```

The caller writes `accumulate(mut input, mut counts)`. A `var` or a
`mut` parameter lets the receiver call a method declared with `mut self`.
An ordinary argument still requires `mut` for exclusive access. Neither
form implicitly consumes a named owner. The cursor is advanced, not
restored, on failure. A record rejected by the table doesn't undo earlier
records. Returning an error borrowing the current line remains illegal
without a valid source. Direct propagation doesn't extend lifetimes.

### Store an outcome, then choose what to do

A caller wants to save the outcome rather than leave immediately. Keep
`Result` as ordinary data. Try one library operation that runs a borrowed
function once and returns its outcome without reporting or retrying:

```text
fn capture[T, E](run: fn() -> T throws E) -> Result[T, E]
```

```text
import std.failure.capture
import display.{show_rows, show_error}

fn refresh() {
    let scan = capture(|| collect())
    match take scan {
        Ok(counts) => show_rows(counts)
        Err(e) => show_error(e)
    }
}
```

Here a display replaces the command's output step. Its two infallible
operations update a local screen from a borrowed table or diagnostic.
Neither retains a reference. The `match` handles the scan only. To keep
the default unsuccessful command exit, use the first program instead. A throwing call that *returns* a `Result` produces a nested result
under `capture`. No implicit flattening.

This experiment deliberately uses a fresh, capture-free closure. A
repeatable `fn()` cannot move a captured socket into a consuming call.
Nor can it lend an arbitrary captured view out of the callback. The
[explicit result design](spool.md) can save a consuming submission with
`let outcome = submit(take batch)` without either restriction. A new
one-use callable or a special capture expression is a real extra cost of
making direct calls the default. Don't assume it away.

## Now consume a job

A print client owns a noncopyable job. It needs to release its input
channel before inspecting the outcome of submission. The provider exposes
`submit(take job: Job) -> Receipt throws SubmitError`. Failure here means
an attempted transfer, not a returned job or permission to replay it.

```text
import queue.{Job, Receipt, SubmitError, submit}
import input.{Channel, close}

fn finish(take job: Job, take channel: Channel) -> Result[Receipt, SubmitError] {
    let saved = attempt { submit(take job) }
    close(take channel)
    saved
}
```

Here `close` only releases a channel and cannot fail. If it can fail, the
caller must [preserve both outcomes](returning.md#let-the-caller-keep-partial-work).
`finish` does **not** throw. Its caller receives a result even on failure.

`attempt` is an alternative to `capture`, not a second recommended API.
The block executes here, once. It has no closure environment to restore
and no permission to defer or repeat the body. A thrown error becomes
`Err`; the normal final value becomes `Ok`. The block catches only
failures from inside its braces. Put acquisition outside if its failure
should still leave the caller. Ordinary ownership checks apply on both
paths. A value moved on only one path cannot be used unconditionally
afterward. A separate closure inside the block still has its own contract.

This works for the display too: `let scan = attempt { collect() }`.
It avoids adding a one-shot callable just to save an outcome. But it
requires a new boundary in the language, including rules for nonlocal
exits and cleanup. In the existing result model, the exact same client
writes `let saved = submit(take job)`. No conversion at all.

[Make close fallible](completion.md) and the two models need the same
public client. The direct version needs two narrow captures internally.
One large capture loses evidence of progress.

## Change a dependency without editing the client

| Provider edit | Direct calls | Design 10 |
| --- | --- | --- |
| A previously plain parser can now fail | Reject a nonthrowing caller. A private `throws` helper can silently gain an exit. | The returned result no longer fits the optional pattern. Handle it at the call. |
| A helper adds a second failure of a type already declared | No signature change. The new exit can skip later work. | A newly fallible call needs handling, but a new failure inside an already fallible call can still be invisible. |
| A status read becomes a mutating method | Rejected on `let`. A `var` caller may now change state with identical source. | An unmarked receiver can't grant exclusive access. |
| The caller must keep a failed outcome | Capture the call, then match the stored value. | Store the ordinary return value. |
| Reading and printing both fail with `IoError` | Capture separately before the causes merge. | Tag the two results before propagation. |

The [Java and Swift controls](../comparisons.md#which-provider-edits-reach-the-caller)
separate these costs. A checked set of failure types is not a record of
which operations ran. A mutable binding establishes permission, not the
reader's ability to spot a new write.

## Which changes earn their place?

**Keep omission and absence distinct.** A tempting shorter program calls
`counts.record(service_name(line))` and makes `record` ignore `None`.
That makes every counter understand the log parser's skip policy. Keep
`if let` until a real producer can offer only validated names without
collecting them or conflating malformed records with irrelevant ones.

**Don't couple the two experiments.** The direct command can instead
write `record(mut counts, name)`. That single edit keeps visible mutation
without restoring any error plumbing. Conversely, `counts.record(name)?`
keeps explicit failure without spelling the exclusive loan. Compare the
first version against both before giving every `var` receiver permission
to call mutating methods unmarked.

## Decision: one return convention

Keep **ordinary results and explicit `?`** in the working design. Don't
add `throws`, `attempt` or a capture API. A call always returns its
declared value. Use `?` when the current function should stop on failure.
Without it the result stays here to inspect, store or return. A bare
discard of a result is an error, not permission to continue silently.

### Change one caller

Use the [same public counter](returning.md#let-the-caller-keep-partial-work)
for two applications. It adds each accepted name to a caller-owned table
and reports `Read`, `Format` or `Count`. Neither application may resume the
scan after failure. The command prints only complete results:

```text
import std.io.stdin
import report.accumulate
import tally.{Counts, print_rows}

fn main() {
    var counts = Counts.new()
    accumulate(stdin().lines(), mut counts)?
    print_rows(counts)?
}
```

The dashboard used to stop on the same failures. Now a malformed record
should show the accepted prefix with a warning. On a read or counting
failure leave the previous display alone and return the original error.
Only the dashboard changes:

```text
import std.io.Lines
import report.{accumulate, Failure}
import tally.Counts
import display.{show_complete, show_partial}

pub fn refresh(mut input: Lines) -> Result[Unit, Failure] {
    var counts = Counts.new()
    let scan = accumulate(mut input, mut counts)
    if let Err(error) = scan {
        if let Format(reason) = error {
            show_partial(counts, reason)
            return Ok(())
        }
        return take scan
    }
    show_complete(counts)
    Ok(())
}
```

Both display operations render synchronously without retaining the table
or failing. The partial display includes the parse diagnostic even when
the first record failed and the table is empty. The two tests borrow the
error. Once the last read ends, `return take scan` forwards it intact.
The new policy handles just one case. A future failure goes back to the
caller by default, not down the preview path.

Before the edit, the dashboard used `accumulate(mut input, mut counts)?`
and went straight to `show_complete`. Removing the marker lets the same
call produce a value to inspect. The [separate client control](../comparisons.md#which-caller-gets-the-prefix)
checks the distinct policies against one unchanged provider.

### Why pay for the marker?

The direct command saves two question marks. Its dashboard can recover
too, but must introduce a handler or a capture boundary around exactly
the call it wants to inspect. A wider boundary can catch a new operation
with the same error type. The [print desk](dispatch.md) shows the cost:
an outage after handoff can look like an input failure. And a [single
early exit](completion.md) can skip checked close in **either** model.

The deciding advantage is that an ordinary value works at all three
scales: stop here with `?`, inspect the same call locally, or pass its
result to another module. No caller needs to convert between a throwing
function and a result-returning one. Keep the command short with the
[entry-point reporter](candidate.md) rather than inventing a public
error type for every script.

This choice doesn't make every failure visible. A provider can still add
a failure under an existing type. Where that changes what a caller may
do, return a domain outcome such as `Full(Job)` or `Unconfirmed(IoError)`.
Neither is permission to infer rollback from an error code.
