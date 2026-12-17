# Change the reader, keep the application

A candidate change to the meaning of `for`, not a compiler feature. The
[service counter](names.md) reads warnings, ignores other records and
prints one row per service in first-seen order. No report should appear
if the last record is invalid. The input team now wants to decode a
compressed stream with a temporary buffer that disappears when the
consumer gives control back.

## Write the command first

```text
import std.io.stdin
import warnings.service_name
import tally.{Counts, record, print_rows}

fn main() {
    var counts = Counts.new()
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
    var counts = Counts.new()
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
an adapter can establish the same exit guarantee. The Rust experiment
models cooperative delivery, not suspension. Whether a new public producer
facility earns its implementation and language cost is still open.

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
Keep this alternative separate from the working cursor until the producer
obligation and failure boundary are convincing.
