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
import timetable.{Trip, fits, reserve}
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
rule as booking, and `trip.fits(group)` is just `fits(trip, group)`.
A nonpositive group, an empty timetable or no fit returns `false` without
changing anything. That is a deliberate policy for this example. A counter
that needs to distinguish invalid requests from full trips should return
distinct outcomes. Silence alone cannot tell you which happened.
A failed display does not undo a booking. This is an in-memory operation,
not a durable reservation protocol.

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
