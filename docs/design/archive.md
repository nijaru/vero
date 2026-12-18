# Stop at the first warning

A support command searches an archive on standard input. Print the first
line starting with `WARN `, or nothing if there isn't one. A dashboard
keeps that same line after the archive closes. Neither client is asking
whether the rest of the archive is intact.

For this format each gzip member contains one UTF-8 line ending in LF.
Validate the entire member, including its checksum, **before** offering
the line. A corrupt member containing `WARN ` isn't a match. Corruption
in the member **after** a valid match must not affect the answer.

## What the caller writes

Start with the [ordinary cursor](iteration.md). Print while the line is
still live:

```text
import std.io.{stdin, find, write_line}

fn main() {
    var lines = stdin().lines()
    if let Some(line) = find(mut lines, |s| s.starts_with("WARN "))? {
        write_line(line)?
    }
}
```

The decoder instead calls a visitor while its buffer is valid. It can't
pause for the caller to inspect a returned view. Let the archive library
own the search and close. Both applications use this helper:

```text
import archive.{Archive, Failure, first}

pub fn warning(take input: Archive) -> Result[Text?, Failure] {
    first(take input, |s| s.starts_with("WARN "))
}
```

```text
import std.io.{stdin, write_line}
import archive.open
import report.warning

fn main() {
    if let Some(line) = warning(open(stdin())?)? {
        write_line(line)?
    }
}
```

```text
import std.io.stdin
import archive.open
import report.warning
import dashboard.{Panel, show}

fn main() {
    var panel = Panel()
    if let Some(line) = warning(open(stdin())?)? {
        show(mut panel, take line)
    }
}
```

`open` owns cleanup on failed construction. On success `first` consumes
the archive. `show` installs the owned text, replacing the old line.
Neither client handles a stop token or manages the decoder buffer. The
command pays for one copy too: it promises not to print until close
succeeds. Printing inside a visit would change that promise.

## Put the stop decision next to the decoder

Two private operations in the archive module:

```text
fn visit(mut input: Archive, mut step: fn(Str) -> Bool) -> Result[Unit, DecodeError]
fn close(take input: Archive) -> Result[Unit, CloseError]
```

`visit` delivers records in order, synchronously. `true` requests another
member. On `false` the driver returns success **before starting another
member**. That rule belongs to the implementation of `visit`, not to
`Bool`. Close releases resources once without draining or validating the
suffix. Don't use a decoder with mandatory full verification for this API.

```text
import std.memory.StorageError
import std.text.text

pub enum Issue { Decode(DecodeError), Save(StorageError) }
pub struct Pair { search: Issue, close: CloseError }
pub enum Failure { Search(Issue), Close(CloseError), Both(Pair) }

fn search(mut input: Archive, matches: fn(Str) -> Bool) -> Result[Text?, Issue] {
    var answer: Result[Text?, StorageError] = Ok(None)
    visit(mut input, |line| {
        if matches(line) {
            answer = text(line).map(Some)
            return false
        }
        true
    }).map_error(.Decode)?
    match take answer {
        Ok(value) => Ok(take value)
        Err(error) => Err(.Save(take error))
    }
}

pub fn first(take input: Archive, matches: fn(Str) -> Bool) -> Result[Text?, Failure] {
    var source = take input
    let result = search(mut source, matches)
    if let Err(end) = close(take source) {
        return match take result {
            Ok(_) => Err(.Close(take end))
            Err(problem) => Err(.Both(Pair(take problem, take end)))
        }
    }
    match take result {
        Ok(value) => Ok(take value)
        Err(problem) => Err(.Search(take problem))
    }
}
```

A failed copy also returns `false`. The `?` on `visit` leaves `search`,
not `first`. Moving it to `first` before `close` would skip checked
cleanup. A failed close discards a successful answer by policy; when
both operations fail the caller gets both causes. An output failure
occurs later and never triggers a second search.

The [multi-file report](archive-report.md) factors the two matches in
`first` into a reusable result operation. Keep this explicit version
as the comparison: both must preserve the same error order.

The driver needs one current member, decoder state and at most one saved
match, not a list of prior lines. A single member can still be large.
The promise is about logical decoding, not the raw stream offset after
buffered input. This consuming search promises no resume position.

## The cross-module edit that breaks it

Extract a logging adapter between `visit` and `step`. `return step(line)`
works. `if step(line) { count += 1 }` followed by `true` also type-checks,
but asks for another member after a match. Rejecting ignored results
wouldn't catch that edit. Even a guard refusing to call `step` again is
too late: the decoder can hit a bad checksum before the next visit.

As in the [traced catalog update](names.md#trace-a-failed-update-without-retrying-it),
give the logging module an observation, not control of the next step.
For example, instrument the predicate in the application:

```text
import trace.inspected

fn traced_warning(line: Str) -> Bool {
    let found = line.starts_with("WARN ")
    inspected(found)
    found
}
```

Pass `traced_warning` to `first`. The logger receives a Boolean and
returns nothing. It never sees the decoder, the temporary line or the
decision to continue. In fact, a true match makes the driver-facing
callback return **false**, even if saving failed.

A replacement decoder must satisfy the stop contract. For an
uncooperative foreign producer, offer a full scan or change drivers;
don't advertise this operation merely because the callback types fit.

| Input or edit | Required observation |
| --- | --- |
| Empty or all ordinary lines | `Ok(None)` after exhaustion and close |
| Bad first checksum, then good warning | Decode failure, no delivery or retry |
| Good warning, then bad checksum | One delivery, no second member started |
| Failed save, then another warning | Save failure, no second member started |
| Good warning and failed close | Close failure, no output |
| Bad checksum and failed close | Both errors, one close |

## What can the two exits share?

Save the outcome, finish the work that still needs the current access,
then return the outcome. The important difference is **which code may
run next**:

| Boundary | Must run | Must not run |
| --- | --- | --- |
| Audit fails after writing 7 | Observe 7, end entry access, record the attempt, return the original error | Retry the increment or restore 6 |
| Valid warning before corrupt member | Finish the save attempt, end delivery, close once, resolve both outcomes | Start the corrupt member, even from close |

In the catalog, returning normally through the provider is exactly what
we want. In a suspended traversal, returning to ordinary producer code
can be the bug. Close on abandonment must have a path that releases
decoder state **without** advancing it. A wrapper that must call the
producer again to discover whether it has finished can't supply that
guarantee. Where the decoder exposes a real single-member read, keep
the loop in the consumer and never request the next member. That option
is unavailable for this push-only source.

**Share the ordering rule, not a new exit construct.** Neither a
cleanup hook nor a consuming callback proves a mandatory projection
was supplied. Conversely, counting deliveries says nothing about reads
between them. If an imported abstraction promises checked projection,
verify one delivery on every successful path through its wrappers.
If it promises consumer-controlled suspension, verify that abandonment
can enter cleanup but cannot resume the producer's ordinary continuation.
Those are separate checks. The two applications above rely on library
implementations, not either proof.

## Is lexical exit worth adding?

The [executed comparison](../comparisons.md#does-break-stop-the-decoder)
separates three things: returning a stop decision, preventing another
callback and preventing another read. A scoped unwind passed through a
helper that ignored its return value. A catching helper could still
resume. Even a pull adapter can resume producer code during cleanup:
Go's `iter.Pull` stopped at the right boundary on `next`, then consumed
the bad member during `stop` with the faulty helper. A real lexical
exit would need to bypass ordinary recovery, run
cleanup once and preserve a competing close failure. A foreign decoder
may not support unwinding through its frames at all.

**Keep the ordinary search operation for this job.** A cursor gives the
consumer control of the next read. A cooperative visitor gives the
producer that control. Neither the `fn` type nor a loop spelling converts
one into the other. Don't admit arbitrary visitors to the [experimental
loop](iteration.md#who-controls-the-next-read). This leaves a narrower
question for custom iteration: can a producer suspend at delivery and
let the consumer alone choose whether to resume, without losing cleanup?
