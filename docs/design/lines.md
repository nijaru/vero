# One reader, two algorithms

The [shared report](iteration.md#share-the-report-not-the-reader) takes a
reader and its `next` function. Now a log viewer also needs the longest
warning from a third-party reader. Each operation starts a fresh scan.
Neither should know how the reader decompresses or stores a line.

## What the viewer writes

```text
import vendor.{open_log, OpenError}
import report.{accumulate, Failure}
import query.max_by
import tally.{Counts, print_rows}
import std.io.{write_line, IoError}

pub enum Problem { Open(OpenError), Scan(Failure), Output(IoError) }

pub fn summary() -> Result[Unit, Problem] {
    var counts = Counts.new()
    accumulate(open_log().map_error(.Open)?, mut counts).map_error(.Scan)?
    print_rows(counts).map_error(.Output)
}

fn main() {
    let best = max_by(open_log()?, byte_len, where: |line| line.starts_with("WARN "))?
    if let Some(line) = best { write_line(line)? }
}
```

These are two entry paths, not a recommendation to read a file twice.
`summary` is an exported operation of the viewer in this sketch. `Problem`
labels opening, scanning and printing for its caller. The command only
reports the first error. Both calls infer the source type. Neither passes
`next`. A fresh source can be borrowed exclusively by `accumulate` or
consumed by `max_by`. For an existing cursor write `accumulate(mut log,
mut counts)` or `max_by(take log, byte_len, where: warning)`.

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

With `adapter.Log` imported, change `open_log()?` in the query to
`Log(open_stream()?)`. In the report wrap the already stage-tagged
acquisition. For a named stream use `Log(take stream)`. Neither library
changes. The new owner contains the stream, not a copy of its bytes.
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
