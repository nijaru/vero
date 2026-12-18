# Change the reader, keep the application

**Use the same pull operation for a loop and a single read.** When
every failed read should propagate, put `?` on the item binding.
Use the explicit cursor when the caller needs to decide what happens
after each read.

## From a file filter to a compressed stream

In the [word counter](candidate.md#count-words-on-a-stream),
`for line? in stdin().lines()` evaluates the source once. Here is the same edit in
the [service counter](names.md#one-decision-at-construction), expanded to
show the operation behind the binding:

```text
import std.io.{stdin, next}
import warnings.service_name
import tally.{Counts, record, print_rows}

fn main() {
    var counts = Counts()
    var input = stdin().lines()
    while let Some(line) = next(mut input)? {
        if let Some(name) = service_name(line)? {
            record(mut counts, name)?
        }
    }
    print_rows(counts)?
}
```

The binding means “read the next item or propagate its error.” It
doesn't unwrap optional items. For a named cursor, `for line? in mut input`
calls `(mut input).next()?` at each step, including the final EOF check.
Resolve that method on the cursor or its declared bound. It must return
`Result[T?, E]`. Bind the payload of `Some` as `T`, stop on `None` and
propagate exactly `E` on failure. A fresh cursor lives through the loop;
a named one stays with its caller. Neither form extends a line's lifetime.

Reject a missing `?` for this fallible cursor, a missing `mut` on a named
cursor, or a saved line still read after refill. A body error exits
without reading again. Only a step that actually runs can fail. The
marker doesn't check opening the stream, convert errors, or promise
a fallible close. Use the explicit loop below when a library needs to
map a read error to `.Input`. A type that only offers a visitor doesn't
gain a pull operation by supporting callbacks.

For gzip, keep `std.io.stdin`, import `gzip.{lines, next}` instead of
`std.io.next` and change just the initializer to
`var input = lines(stdin())`. This proposed adapter starts decoding on
demand. Opening a file would be a separate fallible operation. The
[service counter](names.md) and its reporting policy don't change.

The read returns a result containing an optional line. The `?` handles
failure, including a bad compressed trailer. `None` means clean end of
input. An empty line is still `Some`. The cursor owns the decoder state
and reusable line storage. It can grow that storage for a long record.
It doesn't need to retain the file, allocate a new string for each visit,
or keep a producer's call stack alive. This isn't a zero-copy guarantee.

## Extract the compressed scan

```text
// gzip_report
import gzip.{Lines, next, ReadError}
import warnings.{service_name, ParseError}
import tally.{Counts, record, Problem}

pub enum Failure { Input(ReadError), Format(ParseError), Count(Problem) }

pub fn accumulate(mut input: Lines, mut counts: Counts) -> Result[Unit, Failure] {
    while let Some(line) = next(mut input).map_error(.Input)? {
        if let Some(name) = service_name(line).map_error(.Format)? {
            record(mut counts, name).map_error(.Count)?
        }
    }
    Ok(())
}
```

The gzip module supplies its own cursor and `next`; change the import
when changing the concrete reader. No common erased cursor type is
assumed. As in the [ordinary counter](returning.md#let-the-caller-keep-partial-work),
the caller keeps the cursor and the accepted prefix. The line is valid
only until the next exclusive use or disposal of the cursor. An edit
that saves a line for use after the next read should point to both uses:
**The next read reuses this line's storage. Save an owned copy or finish
using the line before advancing.** Returning an error that borrows this
temporary line would also violate the declared result contract.

A body failure leaves the function before another call to `next`.
The cursor may already have buffered bytes. It hasn't promised to verify
the suffix. A malformed warning followed by a bad gzip checksum therefore
reports the warning if it was delivered first. On a complete scan, a bad
checksum prevents printing. A consumer that needs a verified file before
acting must wait for clean completion. Dropping a cursor is not validation.

The [gzip control](../comparisons.md#can-two-producers-share-one-loop-body)
also caught an important edge case: a newline can finish a record before
the checksum is checked. An unterminated final record needs clean EOF.
Don't publish that partial line on a failed read.

## Share the report, not the reader

Now a second application needs the same report on plain text. Don't
duplicate the scan or require both readers to store their state the same
way. Pass the operation the report needs:

```text
// report
import std.io.ReadError
import warnings.{service_name, ParseError}
import tally.{Counts, record, Problem}

pub enum Failure { Input(ReadError), Format(ParseError), Count(Problem) }

pub fn accumulate[S](mut input: S, next: fn(mut source: S) -> Result[Str?, ReadError] from(source), mut counts: Counts)
    -> Result[Unit, Failure] {
    while let Some(line) = next(mut input).map_error(.Input)? {
        if let Some(name) = service_name(line).map_error(.Format)? {
            record(mut counts, name).map_error(.Count)?
        }
    }
    Ok(())
}
```

```text
import std.io.{stdin, next}
import report.accumulate
import tally.{Counts, print_rows}

fn main() {
    var input = stdin().lines()
    var counts = Counts()
    accumulate(mut input, next, mut counts)?
    print_rows(counts)?
}
```

For the gzip client, change the imports and initializer as before.
The gzip module re-exports the same `ReadError` here. A reader with a
different error type needs an adapter that preserves the diagnostic or a
different report contract. Don't silently erase the difference.

The long part is the declaration, not the loop. `S` is inferred from the
cursor. The function reads its argument exclusively and can lend a line
from that argument for this call. The callback itself needs no mutable
capture. The same `from` rule as for [other callbacks](callback-edits.md)
applies inside the optional success. The generic body can use only that
contract, not facts about a particular buffer. Replacing the reader with
one that hands out storage from an unrelated captured scratch variable
must fail at the callback argument, not in a later specialization.

### What the extra argument buys

An external module can supply `read_event` instead of `next` without
renaming its operation, modifying the report, or declaring conformance.
It still owes the same line, end and failure semantics. In particular,
a valid type doesn't prove the reader will make progress.

| Design | What a new reader needs | What the report knows |
| --- | --- | --- |
| Separate concrete scans | Another copy of the body | Exact reader and operation |
| Pass `next` | A compatible function | One lending operation on an inferred type |
| Static cursor interface | Conformance, possibly via an adapter | A named set of operations; no separate `next` argument |
| Borrowed runtime cursor | A compatible implementation and a dispatch mechanism | One fixed parameter type even when the reader is chosen at runtime |

A [separate-module control](../comparisons.md#what-does-sharing-a-scan-cost)
found no call instructions in the optimized concrete, function-argument
or statically constrained scan for a small external reader. The borrowed
runtime interface kept indirect calls but didn't require a heap allocation.
This is not a speed ranking. In particular, a shared runtime body may save
code when there are many reader types.

**Working choice:** keep the concrete version for one reader. When the
second arrives, pass `next`. That uses the existing callback rules rather
than adding a language feature for one operation. The repeated source
name and long type are real costs. Revisit a named interface if independent
algorithms keep spelling this contract or need several related operations.
Don't put generic parameters on the command or require it to choose
dispatch or storage.

## Search twice without losing the next record

A log inspector compares the first two warnings. It needs the first
line after the next search, but only reads the second during comparison.
A cursor that retains its current line can offer this operation:

```text
fn find(mut self: Lines, matches: fn(Str) -> Bool) -> Result[Str?, ReadError] from(self)
```

```text
import std.io.{stdin, find}
import std.text.text
import display.compare

fn warning(line: Str) -> Bool {
    line.starts_with("WARN ")
}

fn main() {
    var input = stdin().lines()
    if let Some(line) = find(mut input, warning)? {
        let first = text(line)?
        if let Some(second) = find(mut input, warning)? {
            compare(first, second)
        }
    }
}
```

The first search stops immediately after the match. The second starts
at the next logical record, including bytes already buffered. Only the
first match needs an independent copy. If that copy fails, the command
exits before requesting another line. Comparing is synchronous. There is
no output for fewer than two matches and no claim to have checked the
suffix after the second.

Delete the copy and write `compare(line, second)`. Reject the **second**
`find`: **This search can overwrite the first match, still used by
`compare`. Save the first match before searching again.** If the display
needs only the first line's length, save that integer instead.

The [original gate](../design-witnesses.md#gate-1-refillable-each-visits)
rejects a returning search on a refillable *visit*. Keep that rejection.
A visitor might destroy its temporary as it returns. A retaining cursor
can instead finish testing the predicate, then lend **its own** current
storage with `from(self)`. The predicate never returns a view. No general
rule lets callback inputs escape. The [provider control](../comparisons.md#can-the-next-search-reuse-the-buffer)
illustrates why the distinction matters.

### Extract a projection instead

A generic helper doesn't have access to the cursor's private storage.
It can return an independent result supplied by the caller:

```text
// search
import std.lines.LineSource
import std.io.ReadError

pub fn find_map[S: LineSource, R](mut input: S, mut project: fn(Str) -> R?)
    -> Result[R?, ReadError] {
    while let Some(line) = next(mut input)? {
        if let Some(value) = project(line) {
            return Ok(Some(take value))
        }
    }
    Ok(None)
}
```

```text
import search.find_map
import std.io.stdin
import display.show_size

fn warning_size(line: Str) -> Int? {
    if line.starts_with("WARN ") { return Some(line.byte_len()) }
    None
}

fn main() {
    var input = stdin().lines()
    while let Some(size) = find_map(mut input, warning_size)? {
        show_size(size)
    }
}
```

The callback receives a fresh loan per invocation. `R` is fixed outside
that loan. It may carry pre-existing dependencies but cannot acquire a
new one on this line. A callback returning `Some(text(line))` copies
only matches and makes `R` a result: the caller must handle the copy
failure **inside** the match. It isn't EOF or a read error. Prefer the
first command for this ordinary two-match job.

| Edit at the callback boundary | Required response |
| --- | --- |
| Return `Some(line)` | Reject the callback result. A later use could follow a refill. |
| Return `Some(Err(line))` | Reject for the same reason, even when success would own its data. |
| Assign the line to a captured outer slot | Reject the assignment. Exclusive capture access doesn't extend the line's lifetime. |
| Read the same cursor inside the callback | Reject overlapping access at the call. The search has exclusive use until it returns. |
| Return a scalar, report the line synchronously or save an owned copy | Accept. No new loan escapes. |

**Gate decision:** keep caller-driven reads and independent projections.
Allow a dependent search only on a cursor with retained storage and a
declared loan. Don't expose it on a visit-only source, and don't promise
lexical early exit through an arbitrary visitor. This narrows the original
gate to the [working loop](#from-a-file-filter-to-a-compressed-stream);
the following result-valued loop remains an alternative.

## Alternative: make the loop return a result

The [loop overlay](iteration.lark) is separate from the working grammar.
The following sketches test whether removing the named cursor and
`Some` pattern earns a second loop contract. Here `decoder` is a
hypothetical suspendable producer, **not** the pull adapter above.

### Write the command first

```text
import std.io.stdin
import warnings.service_name
import tally.{Counts, record, print_rows}

fn main() {
    var counts = Counts()
    for line in stdin().lines() {
        if let Some(name) = service_name(line)? {
            record(mut counts, name)?
        }
    }?
    print_rows(counts)?
}
```

The last `?` on the loop checks the **read**, including the read that
would have supplied the next line. A `?` inside checks that operation
as usual. No input buffer, visitor, step type or combined error enum in
the command. Replacing `stdin().lines()` with `decoder(stdin())` changes
only the producer, provided it supports [controlled delivery](#who-controls-the-next-read).
The decoder must deliver the same validated lines for
equivalent input. It need not store one after the body finishes.

For `WARN API first`, `INFO ignored`, `WARN db slow`, `WARN API retry`,
print `API 2` then `db 1`. A malformed warning stops before the next
logical read. A later invalid UTF-8 sequence stops a previously successful
scan before `print_rows`. Neither failure undoes updates already made.
The command owns the partial table and drops it. A printing failure can
still leave partial output.

## Extract the operation without losing the failure stage

A library caller wants to keep the partial counts and distinguish a bad
record from a decoder failure. Move the same body into `report`. `Decoder`
can expose a line only during a visit, provided the loop controls whether
it resumes. The client needs neither a returned view nor a per-line copy.

```text
// report
import std.io.{Decoder, ReadError}
import warnings.{service_name, ParseError}
import tally.{Counts, record, Problem}

pub enum Failure { Input(ReadError), Format(ParseError), Count(Problem) }

pub fn accumulate(take input: Decoder, mut counts: Counts)
    -> Result[Unit, Failure] {
    let scan = for line in take input {
        if let Some(name) = service_name(line).map_error(.Format)? {
            record(mut counts, name).map_error(.Count)?
        }
    }
    map_error(take scan, .Input)
}
```

```text
import std.io.{stdin, decoder}
import report.accumulate
import tally.{Counts, print_rows}

fn main() {
    var counts = Counts()
    accumulate(decoder(stdin()), mut counts)?
    print_rows(counts)?
}
```

`scan` is `Result[Unit, ReadError]`. Only completion or a source error
reaches that binding. A body `return` or `?` exits `accumulate` instead;
it cannot be mislabeled `.Input`. The loop is **not** a closure boundary.
There is no `Result[Result[...]]` to unpack. `take input` consumes the
named decoder, not the strings it lends. Returning a parse error containing
a view of the current line is invalid here. Keep an offset, copy the needed
detail or report it while the line lives. A type tag cannot extend a loan.

## What the source must provide

| Source | Access during the body | Result of the loop |
| --- | --- | --- |
| `for trip in trips` | Read a live entry | `Unit` |
| `for trip in mut trips` | Edit a live entry exclusively | `Unit` |
| `for line in stdin().lines()` | Read the cursor's current bytes | `Result[Unit, ReadError]` |
| `for line in decoder(stdin())` | Read bytes local to this visit | `Result[Unit, ReadError]` |

The source contract fixes fallibility, not the body. An array loop with a
fallible write inside still needs only the `?` on the write. A fallible
source still needs handling even if the body is empty. Removing the loop's
`?` in the first command must diagnose the `for` header: **Reading can
fail. Propagate the loop result with `}?` or handle it explicitly.**
Changing a library source from plain to fallible must not silently change
its callers' failure behavior.

A visit-capable source promises sequential, synchronous delivery. It may
not retain, replay or overlap the body. One visit must finish before the
next starts. An early function exit must end the visit, release source
resources once and leave without another logical read. This doesn't undo
buffered read-ahead. A producer needing a fallible finish on early exit
needs an explicit [completion contract](owners.md#what-if-the-last-write-fails);
it can't silently turn a body error into success or another read error.

One possible implementation uses an internal continue-or-exit result to
carry the body's control flow through a producer call. Keep that result
separate from the producer's own failure. Simply passing an ordinary
callback is insufficient: it could swallow the exit and visit again. For example, a decoder could observe a body failure, read another line
and report that later read error instead. A matching function type alone
must not qualify a provider for `for`.

### Who controls the next read?

Prefer a **consumer-driven** implementation where possible. A cursor hands
control to the caller on each successful read. A decoder written as a
suspendable producer could instead pause with its temporary buffer live.
The loop resumes it only after a normal body exit. On an early return it
destroys the paused state without running the next read. Keeping the
buffer live across suspension may increase that state's size. The loan
must end before resume or destruction. No heap allocation or per-record
copy should be required by the protocol itself.

An existing push-only library that invokes a callback and cannot suspend
is the hard case. Don't silently collect its output, create a worker or
pretend a request to stop is enforced. Keep its explicit visitor unless
an adapter can establish the same exit guarantee. The [archive experiment](archive.md) shows why even a pull adapter
can read again during cleanup. The Rust experiment models cooperative
delivery, not suspension. The working design doesn't add a public suspension mechanism for this case.

## When the explicit forms are better

- Use [the cursor](names.md#one-decision-at-construction) to read a header,
  choose a parser and resume from that position. A consuming loop gives up
  the source. A visit-only decoder cannot lend a line after its visit.
- Use [caller-owned buffers](candidate.md#when-the-caller-wants-the-buffers)
  to transfer a winning buffer without copying its bytes. A temporary
  decoder line must be copied if the winner needs to survive. A uniform
  loop spelling does not make these storage contracts interchangeable.
- Use [the explicit visitor](callback-edits.md#repairs-for-the-three-programs)
  to inspect a visitor's result and decide to continue after a recoverable
  per-record error. A normal callback `return` ends just that callback.

The main cost is distance: on a long loop, the trailing `?` is far from
its source. A leading `try for` would flag that sooner but introduce a
second propagation form. Putting `?` on `lines()` would check construction,
not later reads. Implicit propagation would make a fallible source look
infallible. The [separate-module control](../comparisons.md#can-two-producers-share-one-loop-body)
tests the exit protocol, not whether a trailing marker is the best syntax.
Use the [fallible binding](#from-a-file-filter-to-a-compressed-stream)
for pull cursors instead. It keeps the check at the header and leaves
lexical exits with the caller. This trailing-marker experiment also
handled visit-only producers; the binding deliberately does not.
