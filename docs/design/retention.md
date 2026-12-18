# Print the statement tomorrow

The operator wants to change the layout **after** making the sales.
Keep the city and remaining count, not [yesterday's formatted line](statement.md).
An imported recorder now sends a line number to an audit sink after
appending each decision. If that fails, stop taking requests but still
print the statement, including the last row. Don't book it again.

## What the recorder promises

Paper proposal. Read `from` on the thing that survives. Here the list
can acquire dependencies carried by the item. The status cannot.

```text
fn push[T](mut rows: List[T] from(item), take item: T) -> Result[Unit, StorageError]
```

The recorder uses that library operation. `audit.confirm(number)` writes
to a separate sink and returns `Result[Unit, IoError]`. An error doesn't
say how much the sink received.

```text
import std.list.{List, push}
import std.memory.StorageError
import std.io.IoError
import audit.confirm

pub enum Failure { Storage(StorageError), Unconfirmed(IoError) }

pub fn append[T](mut rows: List[T] from(item), take item: T, number: Int) -> Result[Unit, Failure] {
    push(mut rows, take item).map_error(.Storage)?
    confirm(number).map_error(.Unconfirmed)
}
```

Publish these outcomes with `append`. The signature alone doesn't say
which writes have completed. In every case the caller has given up
the item it transferred.

| Outcome | What the caller can rely on | Next action |
| --- | --- | --- |
| `Storage` | No row added, confirmation not attempted. | Deliver the earlier prefix. Check the booking outcome before deciding what is missing. |
| `Unconfirmed` | One row added. The audit sink may have received the number. | Include the row. Reconcile the audit separately; don't append again. |
| Success | One row added and confirmation succeeded. | Continue with the next request. |

None of these outcomes describes inventory. Here the caller already
ran `book`. A [save-first caller](statement.md#can-a-sale-require-a-saved-row)
must split insertion from confirmation, not use this helper as its
precondition. The [service](booking-service.md#can-the-client-start-over-after-busy)
can replay a decision by purchase ID. A row number offers no such guarantee.

Removing `from(item)` must fail **at the push**:
“`rows` may keep a view carried by `item`. Declare `from(item)` on
`rows` or store an independent value.” Check this once for arbitrary
`T`, even if the only current client stores integers.

## Keep the existing timetable

Use the [timetable and its `save` operation](trips.md). `save` copies
only the city bytes and takes the count by value. The resulting `Stored`
has no borrowed fields. Neither the collector nor its caller has to say
anything about retention. This is the same distinction as
[detaching a response](candidate.md#when-can-the-caller-reuse-the-request).
Even though generic `append` permits retention, substituting `Stored`
leaves no loan to retain. The next booking can change the timetable
before printing any row. Substituting `Booking` instead changes that
answer, including when a post-append check fails.

```text
import timetable.{Trip, Booking, Saved, book, save}
import recorder.{append, Failure}
import std.io.{stdin, Lines, next, ReadError, write_line}
import std.memory.StorageError
import std.list.List
import std.text.parse_i32
import std.process.report

enum Stored { InvalidGroup, NoFit, Booked(Saved) }
enum Stop { Read(ReadError), Malformed(Int), AfterSale(StorageError), Record(Failure) }

fn snapshot(result: Booking) -> Result[Stored, StorageError] {
    match result {
        InvalidGroup => Ok(.InvalidGroup)
        NoFit => Ok(.NoFit)
        Booked(sale) => Ok(.Booked(sale.save()?))
    }
}

fn collect(mut input: Lines, mut trips: [Trip], mut rows: List[Stored]) -> Result[Unit, Stop] {
    var number = 0
    while let Some(line) = next(mut input).map_error(.Read)? {
        number += 1
        let group = parse_i32(line).map_error(|error| Stop.Malformed(number))?
        let row = snapshot(book(mut trips, group)).map_error(.AfterSale)?
        append(mut rows, take row, number).map_error(.Record)?
    }
    Ok(())
}

fn main() {
    var trips = [Trip("Oslo", 0), Trip("Lima", 3), Trip("Porto", 4)]
    var rows: List[Stored] = List()
    var input = stdin().lines()
    if let Err(problem) = collect(mut input, mut trips, mut rows) {
        report(problem)
    }
    for row in rows {
        match row {
            InvalidGroup => write_line("Invalid group")?
            NoFit => write_line("No fit")?
            Booked(sale) => write_line(f"{sale.city}: {sale.left} left")?
        }
    }
}
```

**The tempting edit:** remove `snapshot`, change `Stored` to `Booking`
and append the result directly. Now `collect` would need `from(trips)`
on `rows`. Adding it still doesn't fix the loop. At the next `book`:
“An earlier row borrows its city from `trips`. Booking needs exclusive
access to `trips`. Save the receipt before appending or separate the
names from the seat counts.” The same conflict occurs if the caller
catches a recording error and books again before printing.

## Keep the names in one place

For a large statement, make the inventory the only part that changes.
This command owns a fixed route order. Construct both columns together
and keep `book` and `collect` private. `at` is a bounds-checked read
from the names, not a copy. Equal lengths alone wouldn't establish that
the routes agree. Don't export two independently replaceable columns.

```text
import timetable.{Receipt, Booking}
import recorder.{append, Failure}
import std.io.{stdin, Lines, next, ReadError, write_line}
import std.list.List
import std.text.parse_i32
import std.process.report

enum Stop { Read(ReadError), Malformed(Int), Record(Failure) }

fn book(cities: [Text], mut seats: [Int], group: Int) -> Booking from(cities) {
    if group < 1 { return .InvalidGroup }
    var i = 0
    for left in mut seats {
        if left >= group {
            left -= group
            return .Booked(Receipt(cities.at(i).view(), left))
        }
        i += 1
    }
    .NoFit
}

fn collect(mut input: Lines, cities: [Text], mut seats: [Int],
    mut rows: List[Booking] from(cities)) -> Result[Unit, Stop] {
    var number = 0
    while let Some(line) = next(mut input).map_error(.Read)? {
        number += 1
        let group = parse_i32(line).map_error(|error| Stop.Malformed(number))?
        let row = book(cities, mut seats, group)
        append(mut rows, take row, number).map_error(.Record)?
    }
    Ok(())
}

fn main() {
    let cities: Array[Text, 3] = ["Oslo", "Lima", "Porto"]
    var seats = [0, 3, 4]
    var rows: List[Booking] = List()
    var input = stdin().lines()
    if let Err(problem) = collect(mut input, cities, mut seats, mut rows) {
        report(problem)
    }
    for row in rows {
        match row {
            InvalidGroup => write_line("Invalid group")?
            NoFit => write_line("No fit")?
            Booked(sale) => write_line(f"{sale.city}: {sale.left} left")?
        }
    }
}
```

The local array owns the three names. Passing it to `collect` lends
a slice; it doesn't create a second array or store a view of a
temporary. The source is `cities`, not the loop local `row`. A new sale is safe
as soon as `book` returns, even before recording. The list protects the
names, not the seats. In the first version the corresponding point is
when `snapshot` finishes, including a failed copy. Permission to make a
**different** sale never authorizes replay of the current one.

For input `2`, `1`, `4`, fail confirmation on line two. Both clients
print Lima with one seat left, then Lima with zero. Porto still has four.
A failed copy or refused push instead omits the affected row, without
undoing a sale. `Record(Storage(...))` alone doesn't distinguish a lost
sale receipt from a lost refusal; neither is safe to retry blindly.
A broken output stream can still truncate the statement after `report`.
[Reference executions](../comparisons.md#can-a-status-only-helper-retain-a-receipt)
exercise the post-append branch, not storage exhaustion.

## Why not infer it from the element type?

```text
fn review(mut rows: List[Booking], take item: Booking) -> Unit
```

Suppose `review` only reverses existing rows when it sees a sale.
Linking every occurrence of `Booking` would protect the new city even
though the list still contains only yesterday's names. Ignoring the
link everywhere would let `append` hide a loan. Instead, **same type
means same operations, not same backing**. A generic body may rearrange
old rows without permission to keep a new borrowed item. A generic wrapper with two occurrences of `T` follows the same rule. No special treatment for collections.

## When does the statement release the timetable?

Move recording behind a second module. Its caller passes a list
exclusively; the helper lends that same list to the recorder. Neither
call returns a receipt.

```text
import recorder.{append, Failure}
import std.list.List

pub fn record[T](mut pending: List[T] from(row), take row: T, number: Int)
    -> Result[Unit, Failure] {
    append(mut pending, take row, number)
}
```

The outer `rows` and the helper's `pending` name the same destination.
The caller can't use `rows` during the exclusive call. When that access
returns, it sees the **updated** dependencies, not the ones it had
before lending the list. Removing `from(row)` breaks the helper at
`append`, even if it returns the failure unchanged.

Consider a one-sale statement with a borrowed receipt. Start Lima at
three, book two and fail confirmation. The caller reports the problem
and finishes the statement before the next shift. In the following
client fragment, `print_statement` reads the list synchronously and
doesn't retain it. The next shift is a new request, never a retry.

```text
import timetable.{Trip, Booking, book}
import journal.record
import std.list.List
import std.process.report
import display.print_statement

fn main() {
    var trips = [Trip("Lima", 3)]
    var rows: List[Booking] = List()
    let outcome = record(mut rows, book(mut trips, 2), 1)
    if let Err(problem) = outcome { report(problem) }
    print_statement(rows)?
    rows = List()
    let next = book(mut trips, 1)
    record(mut rows, take next, 2)?
    print_statement(rows)?
}
```

The first statement includes Lima with one seat left, even on
`Unconfirmed`. The second shows zero if recording succeeds. On a
printing error the command stops. This variation tests reuse between
statements, not permission to continue the failed input batch.

| Edit before the second booking | Decision from the public interface |
| --- | --- |
| Book before printing the first statement | Reject at `book`. The later print can read a city from this timetable, including after a recording error. |
| Print, then assign `rows = List()` | Accept. Replacing the whole list releases its contents and gives up the old capacity. Keeping the independent status doesn't keep the city. |
| Keep a borrowed city from the first row and use it after rebooking | Reject even with a fresh list. The city still points into the timetable. Save `text(city)?` if only its spelling matters. |
| Substitute an imported `clear(mut rows)` and reuse the list | Reject if the old backing can still be observed. A plain writable parameter forbids new external loans but doesn't promise to remove existing ones. A function that reverses the rows could have the same signature. |

The last refusal costs precision, not safety. The implementation may
really empty the list and keep its capacity. Even returning a list
from `reset(take rows)` can forward the old backing. Proving that
reuse safe would require a public guarantee that the old contents
can't survive. Don't infer it from the name, inspect the helper body
or force a new reset contract on the [owned statement](#keep-the-existing-timetable).
That version can reuse its allocation without borrowing the timetable
in the first place.

## What an importer can rely on

- Only a writable destination can declare sources. A read parameter
  cannot. Without a source, a writable destination may keep its existing
  dependencies or receive independent values. It cannot gain another
  argument's backing. A taken source passes on dependencies already
  carried inside it, never a loan of the disappearing owner. A read or
  exclusive source can also lend its backing where access permits.
  Use `from(value item)` instead of `from(item)` on a destination
  that can only keep dependencies the value already carried, as in
  [copying into a map](names.md#one-lookup-contract-for-names-and-order-ids).
- Snapshot incoming sources before applying effects. Keep old and
  permitted new dependencies on **every exit**. A refusal may actually
  leave the list unchanged; `from` alone doesn't prove that. Ending the
  list or assigning a fresh list releases its old loans if nothing else
  needs them. An opaque `clear` with no replacement guarantee doesn't.
- Charge writes to the surviving cells, including through a moved
  writable descriptor. Rebinding a local descriptor doesn't redirect
  the original contract. If `a` receives `item` and then feeds `b`,
  `b` needs `item` too, not just incoming `a`. A swap needs both
  directions. Track each possible destination, including nested fields;
  reject a route the interface can't express. An alias formed earlier
  must observe the updated dependencies. No self-loans or extra access.
- Check forwarding, trait implementations and callback bodies under
  their published permissions. A captured destination can't keep a
  fresh callback argument past its loan. A return source grants no
  permission to store, and a storage source grants none to return.
  A shared or hidden channel isn't an implicit destination.

Try `append` with [a line](iteration.md) and the next refill conflicts
while the list needs the line. Store `text(line)?` instead. With
[a pixel view](live-frame.md), keeping the pool alive isn't enough:
the frame must retain its slot. Transfer the frame itself or copy the
pixels before releasing it.

The [current checker](../comparisons.md#can-todays-vero-checker-lend-the-match)
already protects a borrowed line stored into a single writable slot
before failure. It rejects `List[Str]` at its declaration. The borrowed
list in this proposal needs [a contract for growth and removal](collections.md#grow-the-list-remove-a-row-reuse-the-storage),
not just permission to use that type. The owned statement doesn't depend on that extension.

The proposed rule doesn't solve the
[private regions problem](../spec/02-ownership-and-borrowing.md#regional-writeback-sources):
a single destination for both names and counts can protect too much.
The [route edit](routes.md) tests hiding that split behind a session
and shows where an owning receipt does more.
