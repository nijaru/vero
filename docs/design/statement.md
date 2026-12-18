# One sale at a time, one statement at the end

The [counter](trips.md#print-before-the-next-sale) printed a receipt before
selling the next ticket. Now the operator supplies a file of requests and
wants one statement at the end. Keep earlier sales if a request is malformed.
Stop at that line, identify it on stderr and print the accepted prefix.
If printing also fails, report **both** problems and exit unsuccessfully.

For `2`, `1`, `0`, `5`, `3` on separate lines, the statement is:

```console
Lima: 1 left
Lima: 0 left
Invalid group
No fit
Porto: 1 left
```

The final count for Lima is zero. Looking up its current inventory at
print time would put the wrong number on the first line.

## Keep what the customer asked for

The customer needs the lines, not editable receipts. Keep the
[timetable module](trips.md#print-before-the-next-sale) unchanged. Build
one owned line while the city is still available. That ends the borrow
before the next sale. Here's the rest of the command in the paper design:

```text
import timetable.{Trip, Booking, book}
import std.io.{stdin, Lines, next, ReadError, write_line}
import std.text.{text, parse_i32}
import std.memory.StorageError
import std.list.{List, push}
import std.process.report

enum Stop { Read(ReadError), Malformed(Int), Storage(StorageError), AfterSale(Int) }

fn save(mut rows: List[Text], result: Booking) -> Result[Unit, StorageError] {
    let row: Text = match result {
        InvalidGroup => "Invalid group"
        NoFit => "No fit"
        Booked(sale) => text(f"{sale.city}: {sale.left} left")?
    }
    push(mut rows, take row)
}

fn collect(mut input: Lines, mut trips: [Trip], mut rows: List[Text]) -> Result[Unit, Stop] {
    var number = 0
    while let Some(line) = next(mut input).map_error(.Read)? {
        number += 1
        let group = parse_i32(line).map_error(|error| Stop.Malformed(number))?
        let result = book(mut trips, group)
        if let Err(error) = save(mut rows, result) {
            if let Booked(sale) = result {
                return Err(.AfterSale(number))
            }
            return Err(.Storage(take error))
        }
    }
    Ok(())
}

fn main() {
    var trips = [Trip("Oslo", 0), Trip("Lima", 3), Trip("Porto", 4)]
    var rows: List[Text] = List()
    var input = stdin().lines()
    if let Err(problem) = collect(mut input, mut trips, mut rows) {
        report(problem)
    }
    for row in rows {
        write_line(row)?
    }
}
```

`parse_i32` checks a signed 32-bit decimal and returns its value as
`Int`. A malformed record isn't a booking. Zero and negative sizes are
valid records and get a business answer. The test corpus uses LF, ASCII
digits, optional minus and an optional final newline. `List()` starts
empty; `push` takes its item and leaves existing rows intact on failure.
The [text contract](README.md#text-and-output) lets a fixed answer use
static bytes. Only a sale needs formatting. Growing the list can still
fail on **any** row. `StorageError` covers both operations. Appending
a borrowed receipt instead would change [what the helper leaves
behind](../comparisons.md#can-a-status-only-helper-retain-a-receipt)
even if its return type stayed the same.

`report` is the command's usual top-level diagnostic and unsuccessful
exit status **without returning yet**. It must not write to the statement
stream. A malformed-line diagnostic includes the line number.
`AfterSale(n)` says the sale on line n stands but its row couldn't be
saved. Other storage failures don't imply a sale on that line. Diagnostics
are best effort; this client doesn't try to report a broken stderr to itself.

Why not just write `collect(...)?`? That would skip delivering the good
rows. Why not book while printing? A failure on the first byte would
then prevent later sales. In this application **every valid request
before the bad line has already run**, even when no output gets through.
The direct command deliberately has [different behavior](trips.md#the-counter-on-a-busy-day).

### Can a sale require a saved row?

Change the policy: **no sale without a row, and no receipt for an
unsold seat**. Keep earlier rows on failure. Reserving list capacity
before `book` isn't enough: formatting the city can still fail. Checking
the result of `book` is too late. Move the seat write instead.

For a command that owns first-fit selection, import `Receipt` instead
of `book`. Keep `save` unchanged and add this private operation:

```text
fn record_group(mut trips: [Trip], mut rows: List[Text], group: Int)
    -> Result[Unit, StorageError] {
    if group < 1 { return save(mut rows, Booking.InvalidGroup) }
    for trip in mut trips {
        if trip.seats >= group {
            let left = trip.seats - group
            save(mut rows, Booking.Booked(Receipt(trip.city.view(), left)))?
            trip.seats = left
            return Ok(())
        }
    }
    save(mut rows, Booking.NoFit)
}
```

Replace the booking and recovery block in `collect` with
`record_group(mut trips, mut rows, group).map_error(.Storage)?`.
Drop `AfterSale`. No other caller changes. The receipt is private
until the statement is printed. The subtraction is safe because the
group is positive and fits. After insertion only an assignment remains.
This relies on [push leaving the list unchanged on refusal](collections.md#construction-access-and-failure)
and on `save` doing nothing fallible after insertion.

If only the timetable knows how to choose a trip, keep the loop there.
It can take a scoped `mut save: fn(Booking) -> Result[Unit, E]` instead
of the list. That keeps formatting out of the library, but gives the
callee a *proposed* booking. A callback that emails the receipt or
appends a row and then fails can publish a sale that never happens.
Neither exclusive access nor calling exactly once prevents that.

Start with three Lima seats. Sell two, then request the last one:

| Second request | Lima seats left | Saved counts in order |
| --- | ---: | --- |
| Original command: refuse insertion after booking | 0 | 1 |
| Save first: refuse insertion | 1 | 1 |
| Save first: append, then fail an audit inside the callback | 1 | 1, 0 (false receipt) |
| Append, assign seats, then fail the audit | 0 | 1, 0 |

A Rust control using a separate recorder checked the callback order at
optimization levels 0 and 3. Each build covered 16 combinations of
success or failure stage with an invalid request, a sale on either
route or no fit. Refusal used an impossible capacity, not heap exhaustion.
The false receipt is a counterexample, not a passing business outcome.

Keep the audit [after both writes](retention.md#what-the-recorder-promises)
and report an unconfirmed audit separately. Prefer the direct operation
when selection is local. Neither version makes two writes durable across
a crash or guarantees that the printer received anything.

### Can the operator run the file again?

Not safely against the same inventory. `AfterSale(2)` means the second
sale **stands**, even if the statement contains only the first row.
A writer failure tells the operator even less about the sales: it
can happen on the first byte after all the bookings. Retrying delivery
from the saved rows doesn't book again, but a partial write can still
duplicate output. Missing rows can't be reconstructed from the final
seat counts.

The [service](booking-service.md#can-the-client-start-over-after-busy)
makes a different promise. It reserves a decision under a purchase ID
before changing inventory and can replay it after a broken connection.
A file line number is useful in a diagnostic, not a purchase ID across
edited or resubmitted files. Don't turn either command's `?` into an
automatic retry.

## Hide the saved row without hiding its loans

Suppose the statement needs to change its wording after booking.
Keep the original city and count in a private row, not a reference
back into today's inventory. The caller still wants to book again
before printing. In the receipt module:

```text
import std.text.text
import std.memory.StorageError

pub struct Row private { city: Text, left: Int }

pub fn save_sale(city: Str, left: Int) -> Result[Row, StorageError] {
    Ok(Row(text(city)?, left))
}

pub fn name(self: Row) -> Str from(self) {
    self.city.view()
}
```

The statement can use `Saved(Row)` alongside the two refusal cases.
On a sale, build `Saved(save_sale(sale.city, sale.left)?)` before the
push. Keep the same failure policy: if either allocation fails the sale
still stands. The saved row outlives the timetable; `row.name()` borrows
**the row**, not the original city. Replacing the row while reading
that name would still be wrong.

Now change the private field to `city: Str` and the initializer to
`Row(city, left)`. With the original signature, reject the initializer
in the receipt module: **the returned row keeps a read of city. Save
the text or publish from(city).** A private constructor doesn't give
the provider permission to extend an input loan.

Publishing `Result[Row, StorageError] from(city)` makes this a different
API. The statement's `save` can no longer push that row into a surviving
list without declaring [what the list keeps](retention.md). Propagating
that permission through `collect` then conflicts with the next booking
on the same timetable. Report the push and its input source first;
don't suggest adding annotations as if they would restore the old
behavior. Keep the snapshot or [separate stable names from seats](#compare-the-storage-choices).

The two edits have different owners. A bad return fails in the provider.
A newly advertised loan makes a previously valid use fail in the client.
The [exported summary](candidate.md#what-crosses-a-private-boundary)
must also cover a moved value, where the function header alone needn't
change.

## Compare the storage choices

| What survives a booking? | What changes for the application? |
| --- | --- |
| Rendered text, above | No change to inventory. One owned line per request, including refusals. Copy the city as part of rendering, not first into a separate receipt. Presentation is fixed at sale time. |
| City and count by value | The display can change later. Swift, Python and Go keep a string value or reference. Rust's copy variant copies the city bytes on each sale. Neither strategy requires retaining the whole timetable. |
| A reference to a stable city and a count | Split immutable names from mutable inventory. Rust's second version borrows from the names only. No per-sale city copy, but the names must outlive the statement and both arrays must stay aligned. |
| Just the booked position | Cheap to store, wrong if the operator reorders or replaces the timetable before printing. An index alone doesn't identify a trip. |

The [structured statements](retention.md) implement both the copy and
split choices on paper. The split version uses this private header:

```text
fn book(cities: [Text], mut seats: [Int], group: Int) -> Booking from(cities)
```

Notice the missing guarantee. Two arrays of equal length can describe
different routes in the same slot. Even the Rust version with equal
lengths in its types relies on pairing the arrays once and keeping them
private to the command. Don't put two independently replaceable arrays
in the public API of a simple counter just to save short string copies.

## What to keep

**Keep one booking operation for both commands.** Leave presentation
with the caller. Use the [same format literal](formatting.md) with
`write_line` for immediate output and `text` for storage. Only the latter
must produce an owned string. Saving after mutation can fail. A product
requiring a statement for every completed sale would need to secure
storage before committing it.

**Swift still has the simpler late edit.** Its client can append the
original result and change the layout in one switch at print time. Here
we either commit to presentation early or save a separate receipt. The
extra storage diagnostics are worth keeping when the application promises
recovery, but they're not a formatting requirement.

[Executed comparisons](../comparisons.md#what-survives-a-failed-statement)
check observable behavior, not the candidate's syntax or memory use.
The reference clients don't recover from allocator exhaustion. Their
shorter storage paths aren't evidence of equivalent failure handling.
