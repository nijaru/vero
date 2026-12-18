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
shared by every consumer, not one per algorithm. `std.io` defines
`Lines`, `ReadError` and `LineSource` together. The standard cursor
declares its conformance there, without depending on a query module.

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
// std.io, alongside Lines and ReadError

pub trait LineSource {
    fn next(mut self: Self) -> Result[Str?, ReadError] from(self)
}
```

```text
// report
import std.io.{LineSource, ReadError}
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
// query
import std.io.{LineSource, ReadError}
import std.memory.StorageError
import std.text.replace

pub enum QueryError { Read(ReadError), Save(StorageError) }

pub fn max_by[S: LineSource](mut input: S, key: fn(Str) -> Int,
    where: fn(Str) -> Bool = |line| true) -> Result[Text?, QueryError] {
    var best = Text()
    var score: Int? = None
    while let Some(line) = next(mut input).map_error(.Read)? {
        if not where(line) { continue }
        let rank = key(line)
        if let Some(previous) = score {
            if previous >= rank { continue }
        }
        replace(mut best, line).map_error(.Save)?
        score = Some(rank)
    }
    if let Some(_) = score { return Ok(Some(take best)) }
    Ok(None)
}
```

The score, not the contents of `best`, records whether anything
matched. With the default predicate a single empty line wins even at
rank zero; a negative first rank wins too. Equal ranks never replace
the first line. `QueryError.Save` means the reader delivered a line
but the query couldn't keep it. No second read happens. A dashboard
can abandon the winner and count subsequent lines on the same cursor.
`QueryError.Read` leaves recovery to the source: for the standard
reader, [buffer growth failure is terminal](reader.md#what-a-failed-read-leaves-behind).
Neither error returns a partial winner or borrows the line.

`Self` is the implementing type. Its module opts in and supplies a public
operation with that signature. A dependency on the reader is allowed;
a dependency on some unrelated temporary is not. Contract operations
are available inside a constrained body, so `next(mut input)` resolves
through the bound, not a search through all functions named `next`.
Conflicting requirements would need qualification. Check the body once
against the declared constraint. Specialization cannot grant new access.

The report relies on **independent errors**. `ReadError` keeps no
line, `ParseError` records an offset, and the counter's error keeps
no key. Adding a borrowed excerpt to `ReadError` would change this
contract even with the same name. `next` could lend it under
`from(self)`, but `accumulate` couldn't forward it without declaring
`from(input)`. `max_by` makes the same independence promise. It advances the reader
but never takes ownership of it. A caller can inspect the cursor or close
it after an error. Resuming depends on the reader; the scan has already
consumed input and does not return a partial winner.
Keep an offset or save independent detail before returning.

```text
// vendor
import std.io.{LineSource, ReadError}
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
import std.io.{LineSource, ReadError}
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
import std.text.byte_len
import std.io.write_line

fn main() {
    var input = Log(open_stream()?)
    let best = max_by(mut input, byte_len, where: |line| line.starts_with("WARN "))?
    if let Some(line) = best { write_line(line)? }
}
```

Neither library changes. The new owner contains the stream, not a copy of its bytes.
Each loan passes through the wrapper and still prevents refill while live.

A local wrapper also lets another application give the same vendor type
a different interpretation. Two incompatible meanings never compete for
one global implementation. For a single local scan it can still be
shorter to [pass the function](iteration.md#share-the-report-not-the-reader).

## Keep a prefix for later

Make the warning prefix a caller setting. The usual command still runs
the query immediately. Extracting it into another module doesn't require
a stored closure:

```text
// immediate
import std.io.LineSource
import query.{max_by, QueryError}
import std.text.byte_len

pub fn longest[S: LineSource](mut source: S, prefix: Str) -> Result[Text?, QueryError] {
    max_by(mut source, byte_len, where: |line| line.starts_with(prefix))
}
```

The caller writes `let best = longest(mut input, prefix)?`. It can
replace the prefix before displaying the winner. If the caller simply
wants to run this later, keep the input and the setting and **move the
call**. No adapter is needed.

### Pass the filtered input to another consumer

Now a helper must return a source that another module can read a line
at a time, stop early or pass to the same reduction. Keep only the
state needed for the next read:

```text
// filter
import std.io.{LineSource, ReadError}

pub trait LineTest {
    fn accepts(self: Self, line: Str) -> Bool
}

pub struct Filtered[S: LineSource, P: LineTest]: LineSource { source: S, rule: P }

pub fn next[S: LineSource, P: LineTest](mut self: Filtered[S, P])
    -> Result[Str?, ReadError] from(self) {
    while let Some(line) = LineSource.next(mut self.source)? {
        if accepts(self.rule, line) { return Ok(Some(line)) }
    }
    Ok(None)
}
```

The filter knows how to read. The caller's module knows what to keep.
A rule is an ordinary value; no closure has to escape.

```text
// search
import filter.{Filtered, LineTest}
import std.io.LineSource

pub struct StartsWith: LineTest { prefix: Text }

pub fn accepts(self: StartsWith, line: Str) -> Bool {
    line.starts_with(self.prefix)
}

pub fn matching[S: LineSource](take source: S, take prefix: Text)
    -> Filtered[S, StartsWith] {
    Filtered(take source, StartsWith(take prefix))
}
```

```text
// main
import search.matching
import query.max_by
import std.text.byte_len
import std.io.{stdin, write_line}

fn main() {
    var selected = matching(stdin().lines(), "WARN ")
    let best = max_by(mut selected, byte_len)?
    if let Some(line) = best { write_line(line)? }
}
```

For `INFO longest`, `WARN aa`, `WARN bb`, print `WARN aa`. The literal
supplies static bytes. With an owned setting use
`matching(take input, take prefix)`. Neither call copies the stream or
the pattern. Any loans already inside `S` still travel with it.

If the setting must remain editable, first do `let saved = text(prefix)?`,
then `matching(take input, take saved)`. A failed snapshot leaves the
reader untouched. Writing `matching(take input, text(prefix)?)` instead
would move the reader before the copy could fail. Argument order matters.

Construction makes no read. Dropping an unused filter releases the
source without calling `next`. Stopping after one match makes no further
request; this says nothing about bytes the source already buffered.
Scanning to completion still propagates a late read fault before output.
`max_by` ranks every line the filter returns. The [original query](candidate.md#a-command-that-reports-the-longest-warning) instead passes a predicate directly.

### When can the filter read again?

**Keep the signature. Check each way out of the body separately.**
`from(self)` says where a returned loan may come from. It doesn't
extend every read in the loop to the lifetime of the result.

Follow `INFO a`, `WARN b`, then a read fault. The first call to the
filter skips the first line, lends the second and stops. It must not
discover the fault until asked for another line. The source and rule
are disjoint fields. `accepts` reads the line during the call and
returns a Boolean, not a place to save it.

| Exit from the inner read or test | What survives | May the filter advance? |
| --- | --- | --- |
| `Some`, test false | Neither the line nor a reference to it | Yes, on this back edge. |
| `Some`, test true | The returned `Ok(Some(line))` carries the read | No back edge. The caller controls the next advance. |
| `None` | No line in the returned `Ok(None)` | Return without another read. |
| `Err` | The independent `ReadError` forwarded by `?` | Return without another read. No promise that this source can recover. |

At the loop head, include dependencies still needed on **any incoming
edge to that point**. A return isn't an incoming edge. Check again if
another iteration can leave new dependencies there. Include later
cleanup reads, not just names used in the next statement. If a miss
instead saves the line in a destination read after the loop, the next
advance must fail. A false predicate doesn't revoke a stored loan.
Nor does an error undo a [write to a surviving argument](retention.md#what-an-importer-can-rely-on).

### Forward one read through another module

```text
// inspect
import std.io.{LineSource, ReadError}

pub fn read_one[S: LineSource](mut input: S) -> Result[Str?, ReadError] from(input) {
    LineSource.next(mut input)
}

pub enum Issue { Input(ReadError), Rejected(Str) }

pub fn checked[S: LineSource](mut input: S) -> Result[Str?, Issue] from(input) {
    if let Some(line) = read_one(mut input).map_error(.Input)? {
        if not line.starts_with("WARN ") { return Err(.Rejected(line)) }
        return Ok(Some(line))
    }
    Ok(None)
}
```

`read_one` works on the filtered or raw reader. The wrapper publishes
`from(input)` because even one success can lend a line. Removing it
must fail at the forwarding call. An importer needs only that header
and the [payload types](candidate.md#what-crosses-a-private-boundary).
While the outcome is pending, protect the reader if a later use can
inspect the line. After a consuming match, keep only dependencies of
the payloads still needed. An independent copy can outlive another
advance, as in the [two-warning comparison](iteration.md#search-twice-without-losing-the-next-record).

`checked` deliberately changes the policy on the **raw** reader.
It reports `INFO a` instead of skipping it. A live `Rejected(line)`
blocks refill just like a successful match. On `Input(problem)`, the
independent error can be kept across another read if the source
permits recovery. Inspecting only the outer `Err` isn't enough to prove
independence. If the error becomes opaque, use its published summary,
not a guess about the most likely variant.

At a conflicting second call, point to `mut input`: **the next read can
replace the line used by the later diagnostic**. Relate the first call's
`from(input)`, the retained payload and that later use. Report first or
save independent text before advancing. Moving the diagnostic after a
new read of the same slot would report the wrong record.

The [Rust control](../comparisons.md#can-the-filter-wait) checks
forwarding but rejects the returning loop itself. [Current Vero](../comparisons.md#can-todays-vero-checker-lend-the-match)
ran the analogous generic loop and rejected stale matches, including
through an imported wrapper. That is evidence for reusing its analysis,
not support for the proposed syntax or every adapter.

### What if the caller supplies the test?

A second application rules out long warnings. It needs the setting
only until the reduction ends, so it can borrow instead of copying.
Nothing in `filter`, `search` or the decoder changes.

```text
// main
import filter.{Filtered, LineTest}
import query.max_by
import std.text.{byte_len, text}
import std.io.{stdin, write_line}

struct Short: LineTest { prefix: Str, maximum: Int }

fn accepts(self: Short, line: Str) -> Bool {
    line.starts_with(self.prefix) and self.maximum >= byte_len(line)
}

fn main() {
    var prefix = text("WARN ")?
    var selected = Filtered(stdin().lines(), Short(prefix.view(), 7))
    let best = max_by(mut selected, byte_len)?
    prefix = text("INFO ")?
    if let Some(line) = best { write_line(line)? }
}
```

Given `WARN abc`, `INFO x`, `WARN ab`, the original rule picks the first
line. `Short` picks the last. This is selection, not an input limit:
the reader still validates the entire eight-byte first line. Moving the
assignment above `max_by` must fail there: **the rule still reads this
prefix during the later scan**. The result is independent, so replacing
the prefix after the filter’s last use is fine. Reading the filter again
after that replacement must fail. Forwarding the filter through a
generic helper preserves that distinction.

### Can the library hide the rule?

A log viewer adds an exact-match option. Show the first match now,
then find the longest **remaining** one on the same reader. The viewer
shouldn't know how the library implements either test or be able to
skip it by reading `selected.source`. Returning a hidden predicate in
the original public `Filtered` would still expose that field.

Replace the search module. Keep the generic filter and consumers:

```text
// search
import filter.{Filtered, LineTest}
import std.io.{LineSource, ReadError}

struct Rule: LineTest { pattern: Text, exact: Bool }

fn accepts(self: Rule, line: Str) -> Bool {
    if self.exact { return line == self.pattern.view() }
    line.starts_with(self.pattern)
}

pub struct Matches[S: LineSource] private: LineSource { inner: Filtered[S, Rule] }

pub fn matching[S: LineSource](take source: S, take prefix: Text, exact: Bool = false)
    -> Matches[S] {
    let rule = Rule(take prefix, exact)
    Matches(Filtered(take source, take rule))
}

pub fn next[S: LineSource](mut self: Matches[S]) -> Result[Str?, ReadError] from(self) {
    LineSource.next(mut self.inner)
}
```

```text
// main
import search.matching
import inspect.read_one
import query.max_by
import std.text.byte_len
import std.io.{stdin, write_line}

fn main() {
    var selected = matching(stdin().lines(), "WARN", exact: true)
    if let Some(first) = read_one(mut selected)? { write_line(first)? }
    let best = max_by(mut selected, byte_len)?
    if let Some(line) = best { write_line(line)? }
}
```

For `INFO`, `WARNING`, `WARN`, `WARN`, exact mode prints `WARN`
twice. Omit `exact:` and it prints `WARNING`, then `WARN`. A fault
on the fourth read leaves the first line printed and stops the scan.
Moving the first write below `max_by` must fail: the reader still
backs `first`. Save independent text before advancing if needed.

The [default](reader.md#which-declaration-runs) keeps the original prefix call valid. A client that named
`Filtered[S, StartsWith]` or accessed its fields must change. Once
`Matches[S]` is public, replacing the private rule needn't affect
either client as long as the exported promises hold. The pattern is
owned. The source still carries its own loans. Privacy hides the
representation, not those dependencies. The literal supplies static bytes;
there is no pattern allocation just to start this search.

A [returned closure](../comparisons.md#what-does-a-hidden-predicate-hide) can express
the test more briefly. To hide the source too, return a reader with
a hidden implementation or wrap it as above. A closure returning just
the longest line would lose pause and resume. Use the named reader
here. This is API encapsulation, not protection against a caller that
already has another way to read the log.

### Is a rule value enough?

For a one-off immediate query, the alternative to declaring `Short`
is just `where: |line| line.starts_with(prefix) and 7 >= byte_len(line)`.
Keep that shorter form. For a reusable reader, a rule value gives an
imported filter both the behavior and the storage contract. It can own
a setting, borrow one or compute without state. No type erasure or
extra allocation is required by this interface.

A local rule can contain a private unsynchronized counter. Passing it
by value does **not** make it safe to capture in the [concurrent server](callback-edits.md#extract-the-server-policy).
Nor can a worker keep a borrowed rule past its input's lifetime. Those
are separate checks from whether a filter can store the rule.

**Keep scoped functions and ordinary stored values.** Don't widen
`fn(Str) -> Bool` to allow storage: doing so would break immediate
callers that lend temporaries. Don't implicitly turn a closure into an
owning rule either. `|line| line.starts_with(prefix)` doesn't say whether
to keep a loan, copy bytes or consume the caller's text. `shared fn`
only changes overlap. A named rule costs a declaration and a method
for a one-off delayed expression. That's a real ergonomic disadvantage,
not evidence that another invocation mode solves capture ownership.

## What the constraint doesn't buy

The report reads names during the loan. The query must own its winner
after the cursor is gone. It can reuse one `Text`, copying each improving
line before the next read. An empty winner differs from no match. Ties
keep the first. A later read error discards even a good winner. Growth
of the winner can fail independently of a read. The
[ordinary query](candidate.md#a-command-that-reports-the-longest-warning)
distinguishes these failures with `QueryError`. A line loan alone does not permit swapping out the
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
default methods or automatic structural matching. Import `query.max_by`
for both the standard reader and the vendor adapter. A dedicated
`Lines.max_by` would save an import but require changing the call when
the source changes. Neither spelling grants access to a vendor's storage.
The [tenant counter](names.md#an-external-naming-rule-for-tenant-reports)
tests a different limit: two well-typed operations can disagree about
which keys are equal.
