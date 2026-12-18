# Collections: what does the caller keep?

Design 10 proposal. Use the same collection whether an element owns
its data or reads it elsewhere. A list owns its slots. A slot containing
`Text` owns the text; a slot containing `Str` holds a read of someone
else's bytes. **The current compiler rejects the second list.** The
[storage restriction](../spec/03-data-and-containers.md#independent-storage)
stays in force while this design is under review.

## Start with a stream

Print the service names in input order, including duplicates. Print
nothing if any warning is malformed. The reader can overwrite its line
on the next call, so keep just the name, not the line or a view into it.

```text
import std.io.{stdin, next, write_line}
import std.list.{List, push}
import std.text.text
import warnings.service_name

fn main() {
    var names: List[Text] = List()
    var input = stdin().lines()
    while let Some(line) = next(mut input)? {
        if let Some(name) = service_name(line)? {
            push(mut names, text(name)?)?
        }
    }
    for name in names { write_line(name)? }
}
```

`service_name` lends part of a validated line. The inner `?` handles
saving its bytes; the outer one handles growing the list. If the second
operation fails, the fresh text is discarded. Neither failure starts
output. A later writer failure can leave a prefix. If partial output is
acceptable, print inside the loop and remove the list entirely.

### Change the question, not the ownership model

| Requirement | Representation and operation | What it costs |
| --- | --- | --- |
| Preserve order and repetitions | Append to `List[Text]` as above. | One independent name per match and contiguous slots. |
| Test whether a service has appeared | `Set[Text]` with a borrowed `Str` query. | Own one key per distinct name. No promise about display order. |
| Count by service | The [counter](names.md#give-one-rule-to-the-whole-table) uses `Map[Text, Int]`. Lookup reads a `Str`; update the count on a hit and save the key on a miss. | Preserve the first spelling and order in the counter's contract, not by assuming hash iteration order. |
| Keep only the longest warning | [Reduce the stream](candidate.md#a-command-that-reports-the-longest-warning) with `max_matching_by`. | Keep a winner, not every match. A later read can still fail. |
| Apply a calculation to every stored value | [Map into a new list](compute.md#1-keep-the-original) or use `for x in mut items` in place. | The new list needs storage. The in-place loop destroys the old values. |

A fixed batch such as `[2, 1]` doesn't ask for growable storage. A
parameter like `lines: [Text]` reads a sequence without taking the
caller's array or list. `mut` permits changing elements, not growing
that sequence. Ask for `mut rows: List[T]` only when the operation needs
the list itself. Iteration borrows the collection; don't resize it from
the body. A [delayed filter](lines.md#pass-the-filtered-input-to-another-consumer)
keeps a source and rule rather than allocating an intermediate list.

### Construction, access and failure

Start empty with `List()`, `Map()` or `Set()` when the destination
supplies the types. Use a fixed batch literal for known inputs. Don't
silently grow a heap collection just because an array crosses a call.
For the paper API, distinguish three operations:

- **Read or edit an element.** Borrow it for the operation. Use a
  checked lookup for a position or key that can be missing. Absence
  isn't an allocation error. A copied scalar can outlive the lookup.
- **Grow or insert.** `push(mut rows, take row)?` consumes the row.
  On growth failure the list is unchanged and the consumed input is
  dropped. An API for retry must instead [return the actual input on
  refusal](spool.md); never promise recovery after successful insertion
  followed by another failure.
- **Plan storage.** `reserve(mut rows, capacity: 4096)?` requests room
  for at least that many elements in total, not 4,096 additional ones.
  It never shrinks the list. This proposal differs from the [current
  API](../stdlib.md). Reservation neither caps growth nor allocates
  storage for each name. A [hard entry limit](names.md#only-specify-a-budget-when-there-is-one)
  is separate application policy.

A library should expose the cheap path without requiring callers to
predict the input size. A fixed-size array needs no growth policy.
An owned list can retain capacity across a clear. Neither fact says
when borrowed backing can be reused.

## Change the source to a stable batch

The dashboard already holds the input lines. It wants to show matches
alongside them, not keep another copy of every name. Keep the parser
and the output loop. Change the storage decision in the collector:

```text
import std.list.{List, push}
import std.memory.StorageError
import warnings.{service_name, ParseError}

pub enum Problem { Format(ParseError), Storage(StorageError) }

pub fn names(lines: [Text]) -> Result[List[Str], Problem] from(lines) {
    var found: List[Str] = List()
    for line in lines {
        if let Some(name) = service_name(line).map_error(.Format)? {
            push(mut found, name).map_error(.Storage)?
        }
    }
    Ok(take found)
}
```

`push` gets a copy of the `Str` descriptor. Both copies still refer to
the same bytes. Returning the list transfers its slots, not those bytes.
The dashboard may release the lines after the last dependent use. It cannot refresh them before displaying the names.
Changing the stream example to save descriptors instead must fail at
`next(mut input)`: the list still needs a previous line. Reserving space
for every descriptor doesn't fix that. Even a short name can keep a
large batch live. Use [independent text](README.md#text-and-output) for
history.

### Does insertion need `take`?

Add a second use: after each successful insertion, count the bytes in
the name for a display limit. The imported [push signature](retention.md#what-the-recorder-promises)
takes its item by value. Requiring `take name` would make the count
illegal unless we first saved the length or made a second binding.
Moving an owner implicitly at last use would let a change from a
view to owned text consume the name without any edit to the call. Instead, **an unmarked name never moves**.

| Change the item and list together | What the caller can do after `push(mut found, item)?` |
| --- | --- |
| Store an `Int` offset | Use the offset again. Keeping its meaning across a refresh is up to the panel. |
| Store a `Str` | Read it again. Clearing the source before displaying the list is still wrong. |
| Store a `Text` | Reject at `item`, even without a later read. Measure first and pass `take item`, or use `text(item)?` to keep two owners. |
| Forward a `take item: T` in a library | Reject in the wrapper. Write `take item` as in [append](retention.md#what-the-recorder-promises), even if today's only caller passes offsets. |
| Require `T: Copy` instead | The unmarked call copies and the helper can reuse the item. That helper no longer accepts owned text. |

A refused push leaves a copied argument usable. It doesn’t return a
transferred owner. The distinction matters even if the only later read
is in the error handler.

The promise is about **what gets copied**, not a constant instruction
count. A transparent record can have many scalar fields. A generic
helper that only forwards should transfer, not demand `Copy`. A
read-only helper should borrow. Neither needs a size cutoff that
changes the program between targets.

Two controls separate these choices. In current Vero, an imported
`pass[T](take x: T) -> T from x` accepted an integer and a string
view with later reads. A named `Text` and an unbounded forwarding
body both got V1002. Explicit transfer fixed the owner call; a
`Copy` bound fixed the forwarding body. Today's compiler also let
the caller reuse an integer after `pass(take x)`. The proposal
instead ends that binding so an explicit transfer means the same
thing inside and outside a generic function.

In C++20 (Apple Clang 21, `-O2`), a helper taking `T item` and
moving it into a vector accepted both a named `string_view` and
a named `string`. Editing the source's first byte changed the preview
but left the 65,536-byte history entry intact. That's a useful
snapshot, but the call didn't show where the bytes became independent.
The panel below makes that decision once for all callers.

## Keep the last successful display

The command above needs only one completed result. The panel needs to
keep showing the old result while it builds a replacement, then let
the user compare the two. Unlike the [count report](lines.md#keep-the-first-report-during-the-next-refresh),
this display preserves duplicates and input order. A malformed warning
rejects the whole refresh. There is no partial preview.

**If every refresh becomes history, collect owned names directly.**
Add two functions to the report module above and import
`std.text.text`. Keep the same parser. Give copying and insertion
one name because the command and the panel both need them together:

```text
pub fn save_name(mut rows: List[Text], name: Str) -> Result[Unit, StorageError] {
    push(mut rows, text(name)?)
}

pub fn snapshot(lines: [Text]) -> Result[List[Text], Problem] {
    var found: List[Text] = List()
    for line in lines {
        if let Some(name) = service_name(line).map_error(.Format)? {
            save_name(mut found, name).map_error(.Storage)?
        }
    }
    Ok(take found)
}
```

The [stream command](#start-with-a-stream) can now import
`report.save_name` and call `save_name(mut names, name)?` instead of
`push(mut names, text(name)?)?`. Nothing borrows the reader after
the call. The panel maps storage failure once, not once per allocation.
Neither caller builds an intermediate list of views.

The host supplies a new batch and owns the current list. The panel
returns the previous list on success:

```text
import std.list.List
import std.memory.swap
import report.{snapshot, Problem}

pub fn refresh(mut current: List[Text], lines: [Text])
    -> Result[List[Text], Problem] {
    var next = snapshot(lines)?
    swap(mut current, mut next)
    Ok(take next)
}
```

Parsing, copying and growth all precede the swap. On failure the host
can discard the new input and keep showing `current`. On success it can
reuse the input before displaying either list. The swap moves list
storage, not the strings individually. If the host doesn't need the
old result, just assign `current = snapshot(lines)?`.

**If saving is rare, borrow for display.** Use `names(lines)?` and
render before recycling the batch. On Save, copy the selected names
while the batch is live. Moving the descriptor list into a history
object wouldn't detach it. This version avoids copying names on
ordinary previews, but a save can fail and must finish before refresh.

**If the user reopens the original document, keep ranges with it.**
Have the parser return checked byte ranges, not just `Str`. A page
owns the immutable document and a private list of ranges. It translates
line-relative positions once and lends text on lookup. This changes
the parser interface and the way callers read rows. Don't locate a
name by searching the line again, or reuse ranges with a newer batch.

A Rust cross-module control ran all three designs with an ignored
one-MiB message, mixed line endings and the ordered names `api`, `λ`,
`api`. The old page kept **1,048,623 input bytes**; the independent
names contained **8 UTF-8 bytes**. Those are logical payload sizes,
not heap usage or a speed comparison. Both builds (optimization 0
and 3) preserved the old display on malformed input, printed no
command output for that input and showed the old names alongside
`db` after success. Clearing the borrowed input before copying history
failed (E0502). Two more builds requested impossible capacity on the
second match, first for the name and separately for the list. In each
case the command printed nothing and the panel kept its old result.
These test reservation errors, not heap exhaustion or writer failure.

## Grow the list, remove a row, reuse the storage

Consider the [split statement](retention.md#keep-the-names-in-one-place).
A receipt has a copied count and a read of a stable city. The operator
wants to take the last receipt out for review, then reuse the list.

| Operation | What stays protected? |
| --- | --- |
| Append Lima, then fail confirmation | The inserted row still needs Lima. `Err` doesn't undo the write. Failure before insertion leaves the list unchanged, but the generic recorder doesn't promise that for every error. |
| Hold a view of the slot, then reserve or append | Reject if the slot will be used again. Growth can move it. Spare capacity isn't permission to overlap an exclusive list operation. |
| Grow with no live slot view | Allow. Move the descriptors intact. The cities must still live. No implicit text copy. |
| Remove the last receipt by value | Its city still lives outside the list. The removed value needn't keep the list alive. A second append may reuse that slot. |
| Replace the list, then rename Lima | Reject if the removed receipt will still read Lima. Save the city first or finish using the receipt. |

Removal transfers one element, without cloning it or dropping it twice.
An empty pop returns `None`. Remaining elements are still owned by the
list. Keep the union of possible external dependencies for a live list,
not one lifetime per runtime index. This is conservative: popping the
last row that mentions Lima needn't prove that all other rows are free
of Lima. [Replacing the whole list](retention.md#when-does-the-statement-release-the-timetable)
is stronger than calling an opaque mutation.

### What must the removal interface say?

`from(rows)` alone can permit a new loan **of** the list. Omitting a
source entirely would lose dependencies **in** its elements. Compare a
narrower contract, using the [existing language's inherited source](../spec/02-ownership-and-borrowing.md#dependent-views)
as a paper [alternative](inherited.lark), not part of the working grammar:

```text
fn pop[T](mut rows: List[T]) -> T? from(value rows)
```

The result can carry dependencies already present in the input value,
not a fresh address into its slots. This cannot authorize returning a
view of an owner that removal destroys. A generic forwarding wrapper
must preserve that restriction to allow immediate reuse. A broader
wrapper is safe but less useful. `pop(mut rows)` stays ordinary.
For independent `T`, no external loan survives either way.

This distinction also applies when removing a map value or set member.
It doesn't by itself solve retaining borrowed keys. Hashing and equality
must remain stable throughout membership; a read-only view alone doesn't
prove that. Keep owned keys in the counter. Lookup never keeps the query.
A scoped [entry edit](names.md#when-a-write-survives-failure) excludes
structural changes until the visit ends.

## What can the current checker reuse?

The [native extraction check](../comparisons.md#can-a-removed-value-outlive-its-slot)
removed an optional element through a generic function and wrapper.
For an owning array, inheriting the value's dependencies was enough.
For a span, inheriting everything also kept the underlying slots lent.
The wrapper had to select the elements alone. Keep the proposed
`from(value rows)` spelling limited to the owning-list experiment.
Don't interpret it as “elements only” on arbitrary inputs.

| Boundary | Reuse | Missing for borrowed lists |
| --- | --- | --- |
| Public interface | [Source resolution](../../src/checked/check/header.rs) and [call transfer](../../src/checked/ownership/expr.rs) distinguish fresh access, inherited values and selected components. | [List operations](../../src/checked/check/list.rs) currently register `pop` without a source. Insertion needs a destination that can retain the incoming element; extraction must forward existing backing into `Some`, not a loan of a slot. |
| Storage | [Type classification](../../src/checked/types.rs) and [carrier paths](../../src/checked/ownership/loans.rs) already follow arrays, options and results. | [Container checking](../../src/checked/check/container.rs) requires independent elements. A list isn't classified as carrying its elements' loans. Simply accepting the type could lose them when the list moves or crosses a generic boundary. |
| Execution | [Native lowering](../../src/backend/mlir/list.rs) prepares capacity, loads a popped value before shortening the live prefix, and drops the suffix on truncation. | These operations rely on checked access. They don't discover external backing or rescue an escaped slot address. A descriptor can move only if its referent stays valid. No new runtime representation has been demonstrated necessary. |

### What the experiments established

These were isolated changes to the compiler on macOS arm64. **The
current compiler still rejects `List[Str]`.** No build checked all
list operations or qualified mutable traversal. The snippets here
use compiler syntax, not the candidate grammar.

**Generic removal** (base `4d6b432`). A trial admitted independent
elements or `Str`, tracked their backing through the list, gave push a
writeback and gave pop an inherited source. The same imported wrapper
worked with owned and borrowed text without a caller-written bound:

    pub fn extract[T](mut rows: List[T]) -> T? from value rows { rows.pop() }
    pub fn forward[T](mut rows: List[T]) -> T? from value rows { extract(mut rows) }

After 512 insertions that each reported failure after writing, the
client removed Lima, inserted Porto, replaced the list and still read
Lima. Omitting both result sources let the owned client check but
pinned the borrowed client's list. The checker rejected omitting the
recorder's writeback, pushing across a live slot view and passing the
generic list to a helper requiring independent storage.

**Last use** (base `fc455c1`). Freeing slots needn't read borrowed
bytes. Keeping the [drop step](../../src/checked/ownership/flow.rs)
without treating it as a read of elements that need no destruction
let the panel refresh after display. A deferred use still blocked
refresh. Don't extend this reasoning to destructors that inspect
borrowed data. Refusing `try_reserve(int.max)` preserved the 256
matches in 512 alternating lines. That tests an impossible size, not
allocator exhaustion.

**Stable iteration** (bases `f347d22` and `990b9f5`). Keep the source
alive through the traversal. Separately track the backing of any
saved result. A temporary can serve a loop without living long enough
to back the caller's saved names.

    for line in tail(lines, mut calls) {
        rows.push(line.str())
        if rows.len() == 2 { return rows }
    }

Binding the slice to a hidden local evaluated it once, but two
[tests](../../tests/each.rs) caught premature moves of the owner or
its field on early return. Even a deferred read to hold the loan
couldn't fix the opposite problem: rejecting a count over a temporary
batch that today's compiler accepts.

Keeping the [visitor call](../../src/checked/body/traversal.rs) and
attributing views of visited text to the evaluated span worked for
both direct return and list insertion. The collector skipped a header,
returned Lima and Porto and never included the extra line. Counting
a temporary batch worked. Saving a view from a temporary batch, a
loop-local copy or a refillable stream failed with V1005.

### Which owner does a saved name keep alive?

Change the dashboard input from owned lines to descriptors over a
document. The same loop now copies a view instead of borrowing text
from a slot. The distinction is visible even within one row:

    pub fn first(lines: Span[(Str, Text)]) -> Str from value lines[*] {
        for line in lines { return line.0 }
        ""
    }

In a disposable build based on `b56df70`, the caller replaced the row
and still read Lima. Replacing the document first failed (V1004).
Changing just the return to `line.1.str()` failed **in the helper**
(V1005): that field owns its bytes. Declaring `from lines` instead
made the helper valid and blocked the caller's row replacement.

The existing `[*]` selector sufficed for these cases. It selects
dependencies already carried by the elements, not an address in the
table. Indexing, direct return and collection agreed. An inline loop
over `slots.span()` also let the caller replace the entire descriptor
list while protecting the document. In contrast, inheriting the
whole span with `from value lines` kept the slots lent too.

The experiment used the checked origin of the view, not a string
exception. One imported `first[T: Copy]` and its forwarding wrapper
ran with both `Str` and byte spans. The stream rejection and all 93
checker, traversal and region tests passed. This doesn't establish
per-field precision for multiple borrowed fields or admit general
view-bearing list elements. The syntax above is a compiler control,
not an addition to the paper grammar.

### Does the caller need an element-only promise?

Move the selection into an imported `first` helper. The ordinary
preview can finish using the name before refreshing the table:

    let name = first(slots)
    show(name)
    refill(mut slots)

A broad `from(slots)` is enough. It also lets the provider later
take a view of text owned by a slot. The harder client hands the
table back before displaying the selection:

    let name = first(slots)
    refill(mut slots)
    show(name)

| Public promise | Effect on the second client |
| --- | --- |
| `Str from(slots)` | Reject at refill. The client can reorder the calls if display is synchronous. |
| Only backing carried by the elements | Allow refill while the document stays live. Changing the provider to borrow slot-owned bytes breaks its promise, as in the mixed row above. |
| Independent `Result[Text, StorageError]` | Use `let name = first(slots)?`. Allow both table and document replacement. Budget for a copy and handle failure. |

**Keep the broad promise in the baseline.** The preview doesn't
require early reuse, and saved history must outlive the document too.
Neither ordinary client needs a narrower annotation. Reopen it for
an interface that must release the table early **and** cannot copy
the selected value. Don't infer the stronger promise by inspecting
a private body. An abstract promise about element backing isn't a
proposal to spell it `from(value slots)`: for a span that would still
include the table loan.

## Decision

**Prefer one list interface. Don't lift the storage restriction yet.**
The [removal control](../comparisons.md#can-a-status-only-helper-retain-a-receipt)
shows why a slot loan is too strong for an extracted descriptor. The
current checker handles a single stored loan; a collection additionally
needs checked propagation through growth, extraction, replacement,
cleanup and generic forwarding. Reject self-referential insertion and
loans that would escape through another owner. This isn't permission to
store task handles, guards or exclusive loans in arbitrary collections.

A narrower alternative works for the statement: store a city index and
count, and keep an immutable city table paired with the rows inside one
session. The dashboard can likewise store checked byte ranges with its
batch. Neither needs a list of views. Both require a stable source and
correct pairing; a bare index into a reordered timetable prints the
wrong city. They don't generalize to an imported parser returning views
without positions or to elements borrowed from unrelated owners.

Keep owned lists as the ordinary default. Before adopting borrowed
lists, require the same generic operations to preserve the distinction
above without exposing per-element bookkeeping to callers. If that
fails, retain the narrower representations rather than adding a second
collection hierarchy or weakening the checker.
