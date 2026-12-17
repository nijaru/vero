# Keep the old name on a ticket

Lima and Porto each have two seats. Sell one, put Porto first and
rename the original Lima departure to Cusco. Sell one more, then restore
the original order and sell a third. Print the receipts **after** closing
the timetable:

```console
Lima: 1 left
Porto: 1 left
Cusco: 0 left
```

An index into today's routes gets the first city wrong. A permanent
route ID still gets it wrong if it resolves to today's name. The receipt
needs the name **as sold**. It doesn't need to own the timetable.

## The command

This paper client uses the [statement recorder](retention.md). Each
request is for one seat. A recording failure stops this batch, not the
sale. The command prints whatever made it into the list.

```text
import routes.{open_day, book, reverse, rename, Desk, Receipt, city, remaining, Route}
import recorder.{Failure, append}
import std.io.write_line
import std.list.List
import std.memory.StorageError
import std.process.report

enum Stop { Storage(StorageError), SoldOut, Record(Failure) }

fn sell_one(mut desk: Desk, mut rows: List[Receipt], number: Int) -> Result[Unit, Stop] {
    if let Some(sale) = book(mut desk) {
        return append(mut rows, take sale, number).map_error(.Record)
    }
    Err(.SoldOut)
}

fn day(mut rows: List[Receipt]) -> Result[Unit, Stop] {
    var desk = open_day("Lima", "Porto", 2).map_error(.Storage)?
    sell_one(mut desk, mut rows, 1)?
    reverse(mut desk)
    rename(mut desk, .First, "Cusco").map_error(.Storage)?
    sell_one(mut desk, mut rows, 2)?
    reverse(mut desk)
    sell_one(mut desk, mut rows, 3)
}

fn main() {
    var rows: List[Receipt] = List()
    if let Err(problem) = day(mut rows) {
        report(problem)
    }
    for sale in rows {
        let name = sale.city()
        let left = sale.remaining()
        write_line(f"{name}: {left} left")?
    }
}
```

`day` has no `from` clause. A receipt is a movable owner, not a loan.
Only the temporary text returned by `sale.city()` needs the receipt.
The script changes order twice, but the recorder never needs a route ID.

## The imported contract

```text
fn open_day(a: Str, b: Str, seats: UInt) -> Result[Desk, StorageError]
fn book(mut desk: Desk) -> Receipt?
fn reverse(mut desk: Desk) -> Unit
fn rename(mut desk: Desk, route: Route, name: Str) -> Result[Unit, StorageError]
fn city(self: Receipt) -> Str from(self)
fn remaining(self: Receipt) -> UInt
```

`Route` has two stable identities, `First` and `Second`, assigned at
opening, not positions in the current search order. `Desk` and `Receipt`
have private storage. Neither exposes a field constructor. This fixed
pair isolates the edit; a dynamic catalog would need checked IDs.

- Open builds two immutable name owners. Rename builds one replacement
  before publishing it. Storage failure leaves the old name in place.
  Reverse changes only search order. Neither operation moves a seat to
  a different departure.
- Book finds the first nonempty route, **retains its current name** and
  decrements that route once. No city bytes copied, allocation or lock
  on this path. No seats means `None` and no mutation. The receipt
  releases one reference on destruction. Reading the name is a loan,
  not another retain. These cost promises accompany the signature;
  absence of `from` alone promises none of them.
- This version is local. A non-atomic owner is neither `Send` nor
  `Share`. Passing these receipts to another worker is a different
  contract, not a reason to charge every local booking for atomic updates.

Inside the provider, the important step is small:

```text
fn sell(mut route: Departure) -> Receipt? {
    if route.free == 0 { return None }
    let label = route.label.retain()
    route.free -= 1
    Some(Receipt(take label, route.free))
}
```

`retain` here is an explicit operation on a private immutable name
owner. Not implicit copying of `Text`, and not a proposed general
reference-counted type. The count must never wrap. This infallible
sketch requires a representation that rules out exhaustion or traps
before overflow. A provider offering recoverable exhaustion must expose
failure before the decrement. No cycles are needed: the name owns only
bytes. A rename never edits those bytes in place.

An injected failure **after** the first append leaves the Lima row in
`rows` even as `day` returns and destroys the desk. Refused list growth
instead loses the receipt, not the sale. Neither outcome licenses a
retry. In a long-running desk, a later independent request can proceed
on either exit. The [controls](../comparisons.md#what-does-a-stable-city-cost)
exercise that continuation as well as normal recording.

## Keep a name, not its input buffer

An importer reads a city from a large record. The view is twelve bytes
long. The record may occupy 64 KiB. Should the caller need to know the
size of the record before keeping the city?

| Public operation | Caller edit | Who pays? |
| --- | --- | --- |
| `fn city(self: Receipt) -> Str from(self)` | Print `sale.city()` immediately. To keep only the name, use `let old = text(sale.city())?`. | Reading is free of copies. The snapshot may allocate and copy the selected bytes. |
| Alternative: `fn city(self: Receipt) -> Text` with immutable value semantics | `let old = sale.city()` survives dropping the receipt. | The provider must already have an independently retainable name or expose a possible failure. Even an immediate read gets an owner unless optimized away. |
| Existing `fn book(mut desk: Desk) -> Receipt?` | Keep the receipt itself with `append(mut rows, take sale, number)`. | The desk prepares the immutable name at open or rename. The sale retains that name once. No second snapshot for the statement. |

**Keep the third path for tickets and the first for arbitrary text.**
Prepare a compact name when it enters the timetable, not once per sale.
If the input is a temporary view, the provider copies its bytes before
publishing the route. If storage is refused during rename, the old
route stays intact. A later reporting error never restarts the sale.

The second interface is attractive for a catalog of already independent
names. It isn't a universal replacement for the first. A decoder would
have to prepare an owner even for lines that the filter rejects, or let a
small result keep a potentially large input alive. A whole string also
needn't be compact: the [truncation control](../comparisons.md#how-much-input-does-a-saved-name-keep-alive)
kept nearly the same memory as a slice of the original page.

## What earned its cost?

| Representation | Reorder while a receipt lives | Rename while it lives | Close before printing |
| --- | --- | --- | --- |
| Independent city bytes | Yes | Yes | Yes |
| Loan from stable names, exclusive access to stock | Yes | Not by replacing the borrowed name | No |
| Owned immutable name handle | Yes | Yes, install a new owner | Yes |

A scoped session can hide both columns: loan the name table once and
project exclusive inventory access for the session. Each receipt borrows
from the names, **not** from the temporary exclusive call. This solves
[the split statement](retention.md) without exposing parallel arrays.
It still can't replace the borrowed city or destroy its owner. A growing
archive of old names could support renaming, but then something must
keep that archive alive and decide when to reclaim it.

**Keep the simple borrowed counter for immediate output.** For this
history, publish an owning receipt. Copying just the name is a sound
alternative when names seldom repeat, but a fallible copy belongs before
the sale and changes the signature. For repeated sales of the same names,
the measured local handle is a better fit. No new lifetime notation or
mandatory sharing follows from this application. Exclusive projections
still need a design for jobs that really must lend writable storage.
