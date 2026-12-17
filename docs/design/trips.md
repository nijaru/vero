# From a departure board to a booking

A paper example for [the working design](candidate.md). Show every trip
that can seat two people, in timetable order.

```text
import std.io.write_line

struct Trip { city: Text, seats: Int }

fn main() {
    let trips = [
        Trip("Porto", seats: 1),
        Trip("Lima", seats: 3),
        Trip("Oslo", seats: 4)
    ]

    for trip in trips {
        if trip.seats >= 2 {
            write_line(trip.city)?
        }
    }
}
```

This prints `Lima` and `Oslo` on separate lines. The loop reads each
entry in order. It does not copy the record or its text, consume the
collection or build a list of matches. A write failure stops the command;
earlier lines may already be visible.

## Reserve the first trip that fits

Now the counter takes a group size and books the first available trip.
Show the options for another group of the same size afterward. Keep the
booking rule in a module that knows nothing about the terminal.

```text
// timetable
pub struct Trip { city: Text, seats: Int }

pub fn fits(self: Trip, group: Int) -> Bool {
    group > 0 and self.seats >= group
}

pub fn reserve(mut trips: [Trip], group: Int) -> Bool {
    for trip in mut trips {
        if trip.fits(group) {
            trip.seats -= group
            return true
        }
    }
    false
}
```

```text
// main
import timetable.{Trip, reserve}
import std.io.write_line

fn main() {
    var trips = [
        Trip("Porto", seats: 1),
        Trip("Lima", seats: 3),
        Trip("Oslo", seats: 4)
    ]
    let group = 2

    if reserve(mut trips, group) {
        for trip in trips {
            if trip.fits(group) {
                write_line(trip.city)?
            }
        }
    }
}
```

Lima now has one seat. Only `Oslo` prints. The display checks the same
rule as booking. `trip.fits(group)` calls the operation declared with
`self` in `timetable`. To write `fits(trip, group)`, import `fits` too.
A nonpositive group, an empty timetable or no fit returns `false` without
changing anything. That is a deliberate policy for this example. A counter
that needs to distinguish invalid requests from full trips should return
distinct outcomes. Silence alone cannot tell you which happened.
A failed display does not undo a booking. This is an in-memory operation,
not a durable reservation protocol.

## When the counter needs an answer

A customer books the last two seats. The next customer asks for two more.
The board looks identical after both requests. The first customer needs a
confirmation and the second needs to hear that no trip fits. A group of
zero should prompt a correction, not a search for more capacity.

Choose the smallest return type that answers the caller's question:

| What does the caller need? | Return | Last seats booked | No trip fits |
| --- | --- | --- | --- |
| Did it work? | `Bool` | `true` | `false` |
| How many seats remain on the booked trip? | `Int?` | `Some(0)` | `None` |
| Should I correct the request, offer alternatives or confirm? | `Booking` | `Booked(0)` | `NoFit` |

For the last case, replace `reserve` in `timetable` with this operation.
Keep `Trip` and `fits` unchanged.

```text
pub enum Booking { InvalidGroup, NoFit, Booked(Int) }

pub fn book(mut trips: [Trip], group: Int) -> Booking {
    if group < 1 { return .InvalidGroup }
    for trip in mut trips {
        if trip.fits(group) {
            trip.seats -= group
            return .Booked(trip.seats)
        }
    }
    .NoFit
}
```

```text
// main
import timetable.{Trip, book}
import std.io.write_line

fn main() {
    var trips = [Trip("Lima", seats: 2)]
    let message = match book(mut trips, 2) {
        InvalidGroup => "Enter a positive group size"
        NoFit => "No trip fits"
        Booked(0) => "Booked the last seats"
        Booked(_) => "Booked"
    }
    write_line(message)?
}
```

The result of `book` supplies the enum type, so its arms need neither
an import of `Booking` nor a repeated type prefix. The `match` produces the message. The only output operation comes after
it. `Booked(0)` tests the count; `Booked(_)` covers every remaining count.
Putting the general arm first would make the zero case unreachable. Reject
that ordering and a missing outcome at the match. An integer pattern alone
cannot cover every booked count, even if today's only trip has two seats.

The count is a snapshot, not a live view or a reservation identifier.
The caller can save the outcome, change the timetable and still report
what happened. The operation checks the group before scanning, stops at
the first fit and returns a tag with at most one integer. It needs no
second search, city copy or result allocation. A failed `write_line` must
not trigger another booking. If the product later needs cancellation, the
count alone will not identify which reservation to cancel.

For a second use of the same traversal, [extract the first successful
result](first-success.md). The shorter concrete loop remains the default
here.

## The counter on a busy day

The fixed messages above hide the most important omission: `Booked(0)`
doesn't say **which trip** sold out. Looking for a trip with zero seats
after the sale can find one that was full before the customer arrived.

Start with Oslo 0, Lima 3 and Porto 4, in that order. Sell two seats.
The command should write `Lima: 1 left` followed by a newline. Sell one
more and it should write `Lima: 0 left`. Neither sale should name Oslo.
If the first write fails after `Lim`, the first sale still happened.
Stop before the next request. Test the inventory in the running process;
this exercise doesn't promise durable storage after a crash.

### Print before the next sale

Replace the scalar result with a receipt. Keep the customer's city in
the timetable and copy the seat count at the moment of sale.

```text
// timetable
pub struct Trip { city: Text, seats: Int }
pub struct Receipt { city: Str, left: Int }
pub enum Booking { InvalidGroup, NoFit, Booked(Receipt) }

pub fn book(mut trips: [Trip], group: Int) -> Booking from(trips) {
    if group < 1 { return .InvalidGroup }
    for trip in mut trips {
        if trip.seats >= group {
            trip.seats -= group
            return .Booked(Receipt(trip.city.view(), trip.seats))
        }
    }
    .NoFit
}
```

```text
// main
import timetable.{Trip, book}
import std.io.write_line

fn main() {
    var trips = [Trip("Oslo", 0), Trip("Lima", 3), Trip("Porto", 4)]
    for group in [2, 1] {
        match book(mut trips, group) {
            InvalidGroup => write_line("Invalid group")?
            NoFit => write_line("No fit")?
            Booked(sale) => write_line(sale.city, ": ", sale.left, " left")?
        }
    }
}
```

For one sale, call `book(mut trips, 2)` and omit the loop. For two,
the first match ends before the next call. No saved string, lookup by
city or second search. The proposed checker must be able to trace a
read of a stored field through direct array iteration back to `trips`.
The loop variable isn't the owner. This doesn't let a [generic
callback](first-success.md) lend an arbitrary temporary.

**Try one output call with several parts.** Write text verbatim and
integers in decimal, with no implied spaces, then one LF. Reject an
unsupported part at the argument. No format string to check and no
intermediate owned message required. Hold the output lock across the
line; that doesn't make a partial I/O failure atomic. Stop on the first
error. A successful call needn't imply durable delivery.

The existing one-text call alone can't express that interface. This is
a proposed standard operation for printable arguments, not evidence that
the language already has heterogeneous variadic functions. Compare it
with Rust's `writeln!(out, "{city}: {left} left")` and Go's
`fmt.Fprintf(out, "%s: %d left\\n", sale.City, sale.Left)`. Both show
the final sentence more directly. If the same sentence also needs to
become a value, test a shared formatting facility before committing to
a special rule just for printing.

### Save before booking again

Try keeping the first result and reading its city after the second call:

```text
import timetable.{Trip, book}
import std.io.write_line

fn main() {
    var trips = [Trip("Lima", 3)]
    let first = book(mut trips, 2)
    let second = book(mut trips, 1)
    if let Booked(sale) = first {
        write_line(sale.city, ": ", sale.left, " left")?
    }
}
```

Reject the second `mut trips`: “The first receipt still reads a city
from this timetable. Print it before booking again or save an independent
copy.” Today's implementation only changes seat counts, but another
implementation could replace the city. The signature grants exclusive
access to the entire timetable.

For a caller that needs independent storage, add this operation to the
timetable module. Call it in the first success arm before the next sale.

```text
import std.memory.AllocError

pub struct Saved { city: Text, left: Int }

pub fn save(self: Receipt) -> Result[Saved, AllocError] {
    Ok(Saved(self.city.to_text()?, self.left))
}
```

This copies the city, not the timetable. **It can fail after the sale.**
Report that distinction; don't call `book` again. Go's immutable strings
let its receipt keep the old name without an explicit byte copy, at the
cost of retaining its backing storage. Rust's borrowed result needs the
same deliberate ownership change as this proposal. [All four reference commands](../comparisons.md#can-the-counter-print-two-receipts)
handled the same partial writes.

Swift challenges a stronger assumption: an exhaustive booking result
can carry a string value that survives the next sale **without a separate
save operation**. Python's `f"{sale.city}: {sale.left} left"` also makes
the message an ordinary value, usable for either printing or saving.
Neither observation proves that retaining or constructing text is free.
Keep borrowing as an option for immediate output. Before making it the
default, compare a value receipt and one expression for both destinations
against the two-step Vero design.

### A saved statement

Now give the operator a day's requests on standard input, one decimal
group size per line. Print a statement at the end instead of printing
each receipt immediately. For the same initial inventory:

| Request | Statement line | Remaining seats (Oslo, Lima, Porto) |
| --- | --- | --- |
| 2 | Lima: 1 left | 0, 1, 4 |
| 1 | Lima: 0 left | 0, 0, 4 |
| 0 | Invalid group | 0, 0, 4 |
| 5 | No fit | 0, 0, 4 |
| 3 | Porto: 1 left | 0, 0, 1 |

The first receipt must still say **1**, even after the second sale.
A malformed line stops input with its line number. Keep earlier sales
and include their rows in the statement. An output error must never
replay a sale. If both input and output fail, account for both.

Compare a receipt that borrows a city with a snapshot that can survive
the next booking. Also try separating the stable timetable from changing
seat counts. Show the complete cost of each choice, including formatting,
storage and any lookup. Don't prescribe a new formatting syntax or a copy
on every sale before writing the clients.

## What the extra words buy

- `var trips` permits changes to this binding's storage. A later read loop
  still gets read access. Making the binding mutable does not silently
  change every iteration over it.
- `reserve(mut trips, group)` lends the collection exclusively. The public
  signature says the operation can change entries, not which one will win.
  A caller cannot keep reading an earlier view of an entry across the call.
- `for trip in mut trips` lends one actual entry per iteration. `return`
  ends the loan, not the write. Changing this to `for trip in trips` must
  fail at `trip.seats -= group`: **this loop reads entries;
  use `in mut trips` to update the timetable**. Never make a writable local copy as a
  fallback. Do not allow replacing the collection during the loan.

`[Trip]` in a parameter accepts a contiguous sequence of any length. The
literal supplies fixed-size storage for three records. Passing it does not
allocate another collection. The callee gets the extent and access to the
entries, not a right to resize the owner's storage. This sketch needs no
new iterator interface, general collection conversion or promise about
where the compiler places the literal.

Why not infer the write from `trip.seats -= group`? It could be buried in
an imported helper. The loop header would no longer tell a reader whether
an entry can change. Conversely, requiring a mutable index would introduce
position arithmetic for a task that never uses a position. The [reference
edit](../comparisons.md#did-the-booking-change-the-timetable) distinguishes
an entry from a local copy.
