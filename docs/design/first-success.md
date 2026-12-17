# Stop at the first result

Keep the [booking counter](trips.md#when-the-counter-needs-an-answer) as
it is. Now a dispatcher also needs to walk a queue in order, changing one
pending job and returning its label. Is there a useful algorithm here, or
just two short loops?

## Start from the caller

Leave validation and the three customer-facing outcomes in `timetable`.
Replace only the loop in `book`. The command and `Booking` stay unchanged.

```text
import scan.first_result

pub fn book(mut trips: [Trip], group: Int) -> Booking {
    if group < 1 { return .InvalidGroup }
    match first_result(mut trips, |trip| {
        if not trip.fits(group) { return None }
        trip.seats -= group
        Some(trip.seats)
    }) {
        Some(left) => .Booked(left)
        None => .NoFit
    }
}
```

The caller writes no type arguments. The first argument supplies `Trip`,
so the callback can use `fits`. Its successful return supplies `Int`, so
`None` means absence of an integer. `return None` exits the callback, not
`book`. `Some(0)` stops the scan. Do not infer from the first return alone.

This version is longer than the original loop. **Keep the loop for a
one-off booking.** The stronger case is a library of domain operations that
already return an optional result:

```text
// dispatcher
import scan.first_result
import queue.{Job, claim_label}

pub fn next_label(mut jobs: [Job]) -> Text? {
    first_result(mut jobs, claim_label)
}
```

`claim_label(mut job: Job) -> Text?` skips inactive entries. For a pending
job it marks the job claimed, replaces its label with an empty value and
returns the original owned text. The returned label survives queue disposal.
The helper does not clone it. This edit changes both the element type and
the result type without introducing a common interface for trips and jobs.

## What the library has to say

```text
// scan
pub fn first_result[T, R](mut items: [T], mut attempt: fn(mut T) -> R?) -> R? {
    for item in mut items {
        if let Some(value) = attempt(mut item) {
            return Some(take value)
        }
    }
    None
}
```

The three exclusive accesses are independent. The scan can change the
sequence's elements. `attempt` may update captured state such as a visit
count. Each call gets exclusive access to one element until it returns.
A named stateful callback needs `mut` at the call site. A plain function
like `claim_label` has no mutable environment to lend; it can supply a fresh
callable. `mut T` doesn't let the callback move a field out and leave a
hole. `claim_label` must leave a valid job.

Visit in order, once per element, stopping immediately at `Some`. Empty
input calls nothing. `None` means **continue**, not **undo**. A callback
that increments a visit count in every record and returns `None` changes
the entire sequence. The booking operation leaves inventory unchanged on
`NoFit` because of where it subtracts seats, not because the scan is atomic.
The traversal needs no collection or heap allocation of its own.

## Edits across the module boundary

| Edit | Proposed diagnostic or consequence |
| --- | --- |
| Move `item.seats` into `scan` | Reject in `scan`: `T` promises no `seats` field. Keep that access in `timetable`. A successful specialization for `Trip` cannot justify it. |
| Read `trips` from the callback to compare another departure | Reject at the capture: the scan already holds `mut trips`. Save the needed scalar before the call. |
| Return a new view of the current job's label | Reject at the callback return: its item loan ends here. Move out an owned label with a replacement or design a separate lending operation. |
| Return only `None` and give no expected result type | Ask for the missing result type at the call. If the intent is to visit every item for its effects, use a loop. |
| Return a copied scalar or transferred owner | Accept. The scan does not need a copy constraint on `T` or `R`. |

A predicate followed by a separate action would fit some searches. Here
`claim_label` already decides eligibility and transfers the label together.
Splitting it would duplicate that decision or require another intermediate
contract. Conversely, this one operation does not justify a `Bookable`
trait, a generic field-access rule or a new closure syntax.

When multiple operations must agree over time, compare [how a table
chooses key identity](names.md). One callback per operation no longer
suffices.

The [Rust control](../comparisons.md#does-extracting-the-loop-force-an-indirect-call)
shows that a known callback can disappear across a library boundary.
Check the generic body against its declaration once. A backend can
specialize that checked body for known callables without changing which
programs are legal. A callback chosen at runtime may still cost an indirect
call. Neither universal inlining nor a separate emitted copy per caller is
part of this proposal.
