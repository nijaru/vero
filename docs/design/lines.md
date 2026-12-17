# One warning report, two applications

Start with the [standalone counter](names.md#one-decision-at-construction).
It reads standard input, ignores unrelated records and prints service counts
in first-seen order. A dashboard now needs the same report from a vendor
stream. On malformed data it should show a marked preview of the accepted
prefix. The command must still print nothing on a failed scan.

## What the command writes

```text
import std.io.stdin
import report.summarize
import tally.print_rows

fn main() {
    print_rows(summarize(stdin().lines())?)?
}
```

The command asks for a finished table. It doesn't create a destination,
choose a recovery policy or name a trait, adapter or error type.
An output failure can leave partial output. The promise of no output on
a failed **scan** is narrower and enforceable.

## What the viewer writes

The host hands the dashboard an open stream. It owns acquisition errors.
The dashboard consumes the stream. The display operations cannot fail.
Before previews it uses the same finished-value API as the command:

```text
import vendor.Stream
import adapter.Log
import report.{summarize, Failure}
import display.show_complete

pub fn refresh(take stream: Stream) -> Result[Unit, Failure] {
    show_complete(summarize(Log(take stream))?)
    Ok(())
}
```

To show a preview, keep the table even when scanning fails:

```text
import vendor.Stream
import adapter.Log
import report.{accumulate, Failure}
import tally.Counts
import display.{show_complete, show_partial}

pub fn refresh(take stream: Stream) -> Result[Unit, Failure] {
    var counts = Counts()
    let scan = accumulate(Log(take stream), mut counts)
    if let Err(Format(reason)) = scan {
        show_partial(counts, reason)
        return Ok(())
    }
    scan?
    show_complete(counts)
    Ok(())
}
```

Only this client adds the table import and the partial display operation.
The vendor adapter stays here, outside the shared report. The nested
pattern reads one particular failure. Everything
else, including a future failure, follows ordinary propagation.

The temporary `Log` owns the stream and can be released immediately after
`accumulate`. Consequently neither the service names in the table nor
the diagnostic in `scan` may borrow its line buffer. The parser can report
a byte offset by value. If it returns the offending text, it must own it.
The table [copies a new spelling only on a miss](names.md#give-one-rule-to-the-whole-table).

| Stream in order | Command | Dashboard |
| --- | --- | --- |
| No warnings | No rows | Replace the previous display with an empty report |
| `WARN api first`, `WARN db ok`, `WARN api again` | Print `api 2`, then `db 1` | Show both rows as complete |
| `WARN bad` first | Report format failure | Show an empty **incomplete** preview and the diagnostic |
| `WARN api first`, `WARN bad`, then a read fault | Report format failure | Preview `api 1`. Never request the faulting record. |
| Read or counting failure after a hit | Report failure, no rows | Keep the previous display and return the error |

## Keep the first report during the next refresh

The dashboard now starts a second request before displaying the first.
The command is unchanged. For this edit the simplest snapshot is the
table we already built. It owns its keys. Move it once instead of
copying it into a display model.

```text
import vendor.Stream
import adapter.Log
import report.{accumulate, Failure}
import warnings.ParseError
import tally.Counts

pub struct Snapshot { counts: Counts, incomplete: ParseError? }

pub fn build(take stream: Stream) -> Result[Snapshot, Failure] {
    var counts = Counts()
    let scan = accumulate(Log(take stream), mut counts)
    if let Err(Format(reason)) = scan {
        return Ok(Snapshot(take counts, Some(reason)))
    }
    scan?
    Ok(Snapshot(take counts, None))
}
```

```text
import vendor.Stream
import report.Failure
import history.build
import display.show

pub fn compare(take first: Stream, take second: Stream) -> Result[Unit, Failure] {
    let previous = build(take first)?
    let pending = build(take second)
    show(previous)
    show(pending?)
    Ok(())
}
```

The history module replaces the synchronous recovery branch, not the
scanner. Here `ParseError` is a copyable byte offset. A borrowed pattern
cannot transfer an owned diagnostic: if it grows an owned excerpt, use
an exhaustive consuming match instead. `Snapshot` and `Failure` expose
public domain types, not the adapter or the table's internal map.

Here `show` reads a snapshot synchronously, marks a preview with its
offset and returns `Unit`. Keep the second result until after showing
the first, even if the second scan failed. In a long-lived panel,
build the replacement before changing the current owner. An input or count failure leaves the previous display intact.

The absence of `from` matters. The returned rows and diagnostic cannot
borrow the decoder, a request arena or a local table. This relies on
`ParseError` carrying an offset by value and the other errors owning
any details they need. The cursor's line
buffer can be reused immediately. The table allocation now belongs to
the display. It **cannot also** be the next request's scratch.

### If the provider reuses storage

Suppose the provider maintains a large table between requests. Keep the
public output independent. Compare three implementations:

| Publication | What can be reused immediately? | What can fail after scanning? |
| --- | --- | --- |
| Transfer the table and leave an empty replacement | The decoder and any separate scratch, not the old table's capacity | Nothing if the empty replacement needs no allocation. Growth belongs to the next request. |
| Reserve room for the live rows, then move their owned names and counts | The cleared table including its capacity | Reserving the destination. Do this before moving the first entry. |
| Copy the retained output | All request storage after the copy | Reserving rows and copying names. Drop a partial destination on failure. |

The second option needs independently movable names. A map implementation
also has to detach its lookup index from those entries. The reference
uses a vector and doesn't establish this cost for a map. If names are
offsets into a shared slab, moving their descriptors does **not** free
the slab for reset. Transfer its owner as well or copy the live bytes.
An independently owned report may keep spare capacity; it doesn't make
the [compact text snapshot](README.md#text-and-output) promise for an
entire table.

On scan failure, release owned entries before reusing the workspace.
On malformed input, first preserve the offset. If publishing that
preview can also fail, keep both causes, as in [checked completion](archive-report.md).
That's a change to the error contract, not a transparent optimization
of `build`. With reusable storage, put cleanup outside the fallible
helper so an early `?` doesn't skip it.

A lending alternative would have to say `-> view Counts from(work)`.
A wrapper must preserve that source. Reject the **next reset** if
`show(previous)` still needs those rows: “The earlier report reads
this workspace. Display it before reset or return an owner.” This is
the same [reset rule as for frames](storage.md), not a new kind of loan.

**Default to transfer.** The [held-reader comparison](../comparisons.md#what-survives-the-next-refresh)
found a reason to move individual rows when a small report retains a
large reservation. It didn't establish a general speed advantage or
justify a storage policy argument on every refresh.

## What extraction costs

Compared with the standalone command, the shared report introduces one
bounded scan, a finished-value wrapper and one three-case error type. The three conversions
belong at the read, parse and count operations, where their meaning is
known. They replace three unlabelled exits in the original loop. The
command adds no conversions. The dashboard introduces one recovery
branch. The unmodifiable vendor needs [one adapter](#when-the-vendor-cant-change),
shared by every consumer, not one per algorithm. `LineSource` belongs to
the library, not either application.

Don't add an `Open | Scan | Output` wrapper to either client. The command
reports all uncaught failures and the dashboard neither opens the stream
nor prints rows. Such a wrapper would make sense for a public operation
that owned all three stages and whose caller had to distinguish them.

The [combined control](../comparisons.md#does-extraction-change-the-report)
tests the scan and output policy, not the proposed wrapper or patterns. It compares the original and extracted scans and checks the dashboard using
the vendor's reusable scratch. This is the working application; earlier
[return](returning.md) and [direct-call](direct.md) sketches are alternatives.

## What the libraries promise

The [working generic rule](candidate.md#when-a-generic-needs-a-trait)
uses a static constraint. It names the operation both algorithms need,
not an object representation. This is a paper design, not a compiler
feature.

```text
// std.lines
import std.io.ReadError

pub trait LineSource {
    fn next(mut self: Self) -> Result[Str?, ReadError] from(self)
}
```

```text
// report
import std.lines.LineSource
import std.io.ReadError
import warnings.{service_name, ParseError}
import tally.{Counts, record, Problem}

pub enum Failure { Input(ReadError), Format(ParseError), Count(Problem) }

pub fn summarize[S: LineSource](mut input: S) -> Result[Counts, Failure] {
    var counts = Counts()
    accumulate(mut input, mut counts)?
    Ok(take counts)
}

pub fn accumulate[S: LineSource](mut input: S, mut counts: Counts)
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
fn max_by[S: LineSource](take input: S, key: fn(Str) -> Int, where: fn(Str) -> Bool)
    -> Result[Text?, ReadError]
```

`Self` is the implementing type. Its module opts in and supplies a public
operation with that signature. A dependency on the reader is allowed;
a dependency on some unrelated temporary is not. Contract operations
are available inside a constrained body, so `next(mut input)` resolves
through the bound, not a search through all functions named `next`.
Conflicting requirements would need qualification. Check the body once
against the declared constraint. Specialization cannot grant new access.

```text
// vendor
import std.lines.LineSource
import std.io.ReadError
import events.{Session, read_event}

pub struct Log: LineSource { session: Session }

pub fn next(mut self: Log) -> Result[Str?, ReadError] from(self) {
    read_event(mut self.session)
}
```

The session stays in the reader. Returning a line from a temporary session
would be invalid. The wrapper forwards one read; no intermediate `Text`
is needed. The provider can also implement `next` directly. A downstream
user of a vendor type they can't edit can own it in a local wrapper. No
global registry or retroactive conformance is needed.

Changing `next` to return just `Str?` should fail at the provider:
**`LineSource.next` must distinguish an input failure from end of input.
Expected `Result[Str?, ReadError]`, found `Str?`.** Removing conformance
should instead point at both importing calls. A compatible spelling alone
doesn't certify the reader's intent. Neither can a declaration prove that
the implementation doesn't swallow errors or repeat records.

## When the vendor can't change

Suppose the vendor supplies only `Stream` and `read_event`. The application
can't add a conformance to that type by importing a module. It can make
the conversion explicit at the point where it acquires the stream:

```text
// adapter
import std.lines.LineSource
import std.io.ReadError
import vendor.{Stream, read_event}

pub struct Log: LineSource { stream: Stream }

pub fn next(mut self: Log) -> Result[Str?, ReadError] from(self) {
    read_event(mut self.stream)
}
```

The same adapter also supports the independent longest-warning command.
This is a different executable, not a second pass over a consumed stream.

```text
import vendor.open_stream
import adapter.Log
import query.max_by
import std.io.write_line

fn main() {
    let input = Log(open_stream()?)
    let best = max_by(take input, byte_len, where: |line| line.starts_with("WARN "))?
    if let Some(line) = best { write_line(line)? }
}
```

Neither library changes. The new owner contains the stream, not a copy of its bytes.
Each loan passes through the wrapper and still prevents refill while live.

A local wrapper also lets another application give the same vendor type
a different interpretation. Two incompatible meanings never compete for
one global implementation. For a single local scan it can still be
shorter to [pass the function](iteration.md#share-the-report-not-the-reader).

## What the constraint doesn't buy

The report reads names during the loan. The query must own its winner
after the cursor is gone. It can reuse one `Text`, copying each improving
line before the next read. An empty winner differs from no match. Ties
keep the first. A later read error discards even a good winner. Growth
of the winner can fail; the query must cover that in `ReadError` just as
[the ordinary query](candidate.md#a-command-that-reports-the-longest-warning)
covers buffer growth. A line loan alone does not permit swapping out the
reader's storage.

In the [reference control](../comparisons.md#what-can-a-line-source-lend),
1,024 consecutive improvements of lengths 1 through 1,024 required
524,800 bytes of winner copies, despite ending with only 1,024 bytes.
That's one additional pass over those bytes, not 524,800 bytes of live
storage. A concrete reader with exchangeable buffers could instead swap
on improvement. Keep [caller-owned buffers](candidate.md#when-the-caller-wants-the-buffers)
for that control. Don't require every source to surrender a buffer or
promise the generic query is as cheap as the concrete one.

## Does the name earn its place?

For one local algorithm, [pass the operation](iteration.md#share-the-report-not-the-reader).
It works even when the vendor neither knows about nor implements our
interface. A generic function alias such as `Next[S]` could shorten the
callback declaration but every caller would still have to supply the
right operation. It wouldn't move a compatibility error to the provider.

For these two independently maintained libraries, **prefer the named
constraint**. A caller chooses a source once, rather than pairing each
value with the same operation at every call. The provider owns the
promise and gets the diagnostic. The cost is a declaration and sometimes
a forwarding adapter. A type with two different ways to read should use
distinct adapters or pass a function, not rely on ambiguous lookup.

The working design needs neither runtime interface values nor inheritance,
default methods or automatic structural matching. It also doesn't make
`max_by` a method on every conforming type: the viewer imports a free
function, while the standard reader can keep its familiar dot call.
The [tenant counter](names.md#an-external-naming-rule-for-tenant-reports)
tests a different limit: two well-typed operations can disagree about
which keys are equal.
