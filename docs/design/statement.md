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
import std.memory.AllocError
import std.list.{List, push}
import std.process.report

enum Stop { Read(ReadError), Malformed(Int), Storage(AllocError), AfterSale(Int) }

fn save(mut rows: List[Text], result: Booking) -> Result[Unit, AllocError] {
    let row = match result {
        InvalidGroup => text("Invalid group")?
        NoFit => text("No fit")?
        Booked(sale) => text(sale.city, ": ", sale.left, " left")?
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
    var rows = List.new()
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
digits, optional minus and an optional final newline. `List.new()` starts
empty; `push` takes its item and leaves existing rows intact on failure.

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

## Compare the storage choices

| What survives a booking? | What changes for the application? |
| --- | --- |
| Rendered text, above | No change to inventory. One owned line per request, including refusals. Copy the city as part of rendering, not first into a separate receipt. Presentation is fixed at sale time. |
| City and count by value | The display can change later. Swift, Python and Go keep a string value or reference. Rust's copy variant copies the city bytes on each sale. Neither strategy requires retaining the whole timetable. |
| A reference to a stable city and a count | Split immutable names from mutable inventory. Rust's second version borrows from the names only. No per-sale city copy, but the names must outlive the statement and both arrays must stay aligned. |
| Just the booked position | Cheap to store, wrong if the operator reorders or replaces the timetable before printing. An index alone doesn't identify a trip. |

For the split layout the alternative Vero header would be:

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
with the caller. The current proposal uses the same sequence of parts
in `write_line` for immediate output and `text` for storage. Only `text`
must produce an owned string. These are proposed library operations, not
a proven implementation of generic formatting. An explicit storage error
after mutation is real, not a reason to make every sale transactional.
A product requiring a statement for every completed sale would need to
secure storage before committing the sale.

**Vero loses on two ordinary edits.** The Swift client can append the
original result, then change the layout in one switch. Here we either
commit to presentation early or design another stored type. And the
Python, Swift and Rust clients all spell the receipt in reading order
inside one string. The proposed parts list is more punctuation for a
worse preview of the line. Test one interpolated expression both as
direct output and as stored text. Require a clear answer about when
formatting runs, who owns the result and where an allocation can fail.
Don't add a second error convention to get there.

[Executed comparisons](../comparisons.md#what-survives-a-failed-statement)
check observable behavior, not the candidate's syntax or memory use.
The reference clients don't recover from allocator exhaustion. Their
shorter storage paths aren't evidence of equivalent failure handling.
