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
| Keep only the longest warning | [Reduce the stream](candidate.md#a-command-that-reports-the-longest-warning) with `max_by`. | Keep a winner, not every match. A later read can still fail. |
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
            push(mut found, take name).map_error(.Storage)?
        }
    }
    Ok(take found)
}
```

`Str` is a copyable descriptor. Passing it by value must preserve its
backing. `take name` transfers the descriptor, not the service bytes.
Returning the list transfers its storage,
not the source bytes. The dashboard may release the lines after the
last dependent use. It cannot refresh them before displaying the names.
Changing the stream example to save descriptors instead must fail at
`next(mut input)`: the list still needs a previous line. Reserving space
for every descriptor doesn't fix that. Even a short name can keep a
large batch live. Use [independent text](README.md#text-and-output) for
history.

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

### Smallest useful prototype

A disposable compiler experiment based on `4d6b432` tested a narrower
question: can the same imported helper remove owned and borrowed text
without declaring both independent? **Yes, in the cases tested.** The
checkout's compiler still rejects `List[Str]`.

The experiment inferred an element requirement from `List[T]`:
accept independent values or `Str`. It tracked backing through the
list, gave push a writeback and gave pop an inherited source. Neither
the caller nor the helper had to name a new trait. In current syntax:

    pub fn extract[T](mut rows: List[T]) -> T? from value rows { rows.pop() }
    pub fn forward[T](mut rows: List[T]) -> T? from value rows { extract(mut rows) }

Both clients ran natively on macOS arm64. The borrowed client also
ran with 512 insertions that each reported an error after the write.
It removed Lima, inserted Porto, replaced the list and still read Lima.
The checker rejected replacing Lima's backing too early, pushing with
a live span of the slots, omitting the recorder's writeback and passing
the generic list to a helper requiring independent storage. Omitting
both result sources still let the owned client check, but pinned the
borrowed client's list. The inferred element requirement answers what
can go **in**. It doesn't tell the caller what can come **out**.

### Can the dashboard keep its ordinary loop?

**Yes for a stable input span in a second disposable build** based on
`fc455c1`. The first build accepted `lines[i].str()` but rejected
`for line in lines` at the push. The [traversal checker](../../src/checked/body/traversal.rs)
checks a visitor whose parameter might refer to a temporary. A
read-only receiver alone doesn't prove where that item came from.

The second build checked a simple read binding over an immutable
`Span[Text]` local as a projection of that span at the current index.
The loop didn't copy the text. Both spellings ran through the same
helper returning a borrowed string. The caller counted 256 Lima
matches among 512 alternating lines. A separate run refused
`try_reserve(int.max)` and preserved the length and count. This
exercised an impossible size, not allocator exhaustion.

| Edit | Result in that build |
| --- | --- |
| Clear the input before displaying the names | V1004 at clear |
| Save a view of a loop-local text copy instead | V1004 at the local whose storage would expire |
| Change the source to a stream that replaces its buffer between visits | V1005 at push; saving owned text instead preserved both records |
| Clear after display, but defer another use of the list | V1004 at clear |

**Freeing slots needn't read borrowed bytes.** Initially the input
stayed pinned until the list left scope. The [cleanup plan](../../src/checked/ownership/flow.rs)
counts destruction of a dependent owner as a use. The experiment kept
the drop step but stopped treating it as a read of element backing
when the list elements needed no destruction. The caller could then
refresh immediately after display, without a nested block. Don't apply
that reasoning to destructors that can inspect a borrowed value.

### What if a helper returns the slice?

**Keep the source alive for the traversal. Track saved values against
the backing of that source.** These are different obligations. A
temporary batch can serve an entire loop without living long enough
to back its caller's saved names.

An imported collector skipped a header and stopped after two names:

    for line in tail(lines, mut calls) {
        rows.push(line.str())
        if rows.len() == 2 { return rows }
    }

A build based on `f347d22` bound the slice once in a hidden local.
The helper ran once on early return, `break` and header-only input.
But two [traversal tests](../../tests/each.rs) caught moves of the
source owner or its field before traversal cleanup. A synthetic
deferred read restored those rejections but didn't fix the opposite
problem: the hidden local rejected even counting matches in
`tail(make(), mut calls)`, which current Vero runs. Reject that rewrite.

A disposable build based on `990b9f5` kept the existing
[visitor call](../../src/checked/body/traversal.rs). For a read of
`Span[Text]` only, it attributed a view of the visited text to the
already evaluated receiver. It used that same source for a write to a
captured list and for a value returned directly from the loop. No
second evaluation, hidden owner or dummy read was needed.

| Client edit | Result in the visitor experiment |
| --- | --- |
| Count matches in a slice of a temporary batch | Ran; one helper call |
| Collect from a named batch and return early | Ran; Lima and Porto, not the header or the extra record |
| Replace the list with `return line.str()` | Ran; Lima, or the fallback for a header-only batch |
| Clear the input before using either result | V1004 at clear |
| Save a name from a temporary batch, a loop-local copy or a refillable stream | V1005 for both list insertion and direct return |

All 42 checker and 27 traversal tests passed in the final build.
This supports retaining the ordinary loop. It doesn't prove that
any read-only producer lends stable items. Nor does it establish
what to inherit when the element itself contains a view: the slot
and the bytes it points at can have different owners. No build
gated all other list operations or qualified mutable traversal.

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
