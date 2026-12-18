# What should `Desk(seats: 1)` mean?

The [booking service](booking-service.md) used to start with
`Mutex.new(open(1))`. Nothing was opened. The one was the number of
seats, not a file descriptor, a worker count or a lock setting.

For a single counter:

```text
import sales.{Desk, Order, book}
import std.io.write_line

fn main() {
    var desk = Desk(seats: 1)
    let reply = book(mut desk, Order(id: 7, group: 1))
    if let Booked(left) = reply {
        write_line(f"Booked: {left} left")?
    }
}
```

For overlapping handlers, change who owns that same value:

```text
import sales.{Desk, book}
import std.sync.{Mutex, with_lock}
import fixture.serve_orders

fn main() {
    let desk = Mutex(Desk(seats: 1))
    serve_orders(|order| {
        with_lock(desk, |state| book(mut state, order))
    })?
}
```

The [transport](booking-service.md#put-the-socket-outside-the-decision)
encodes the decision after the lock is released. Neither `Desk` nor `book` needs to
know which client called it. `Mutex` consumes a fresh value here. With
an existing owner the call is `Mutex(take desk)`.

## Tell the caller what to supply, not what to store

A plain record needs no separate constructor. `Order` has two public
fields and takes the corresponding arguments. Adding a required field
changes that contract. That's appropriate for an order that now needs
a departure ID. It's wrong for a private retry table.

For a type that owns its representation, put the public inputs in the
declaration. Here is the edit in the sales module:

```text
pub struct Desk(seats: UInt): Send { free: UInt = seats }
```

```text
pub struct Desk(seats: UInt): Send {
    free: UInt = seats,
    seen: Map[Int, Record] = Map()
}
```

The exported constructor in **both** versions is `Desk(seats: UInt)`.
No generated all-fields alternative. The header makes the fields module
private. Callers can't reset `free`, inject `seen`, destructure private
storage or reconstruct an existing desk from its remaining seats. That
last operation would lose the history even if the current count were right.
`Send` still has to hold after the edit. This is source-level reasoning,
not a promise that the layout or binary interface stayed the same.

The [cross-language controls](../comparisons.md#does-a-default-protect-the-retry-table)
distinguish a convenient default from protected state. An imported Zig
aggregate let a caller invent a successful sale. A Python dataclass kept
its table out of the constructor but lost it on reconstruction. Swift's
explicit initializer protected the representation through the edit.

Use one privacy rule: callers can see fields only on a transparent
record. For hidden storage, the public interface says how to get a value:

| Caller | What the module guarantees |
| --- | --- |
| `Desk(seats: 1)` | Every `UInt` works. The header supplies the entire public construction contract. |
| `limits(minimum: 1, maximum: 8)?` | Some pairs are invalid. The module exports a checked function and keeps direct construction private. |

Don't publish both ways to build the same state. A public unchecked
constructor would bypass validation. Requiring a checked factory for
every desk would invent a failure the caller can't encounter. An
infallible factory would work but repeat the header and field mapping.
Use the same label, default and transfer rules for both forms.

## Ordinary defaults, explicit failure

- Arguments obey ordinary access rules. Evaluate supplied arguments once
  in source order. Fill omitted defaults afresh in declaration order, then
  initialize each field once in declaration order. Initializers read inputs,
  not a partially built `self`. Every stored field in a type with an input
  list needs an initializer. A constructor input isn't an extra field.
- Keep the short form for total construction: constants, input reads or
  transfers and other total value constructors. No arbitrary user calls,
  I/O, spawning, hidden shared object, or unchecked failure in defaults.
  Reject cycles. `Map()` is a fresh empty value, not a preallocated table.
  In [the hosted table](names.md#store-the-policy-not-a-callback),
  `policy: P = take policy` moves the input once. No implicit cloning.
- Labels are part of the interface. As with `Trip("Lima", seats: 3)`, use
  positional arguments in order or name them. Skipping a default requires
  naming the later argument. Never guess a constructor by inspecting which
  private fields happen to match. A [counter](names.md#one-decision-at-construction)
  can start as `Counts()` or `Counts(identity: .AsciiInsensitive)`;
  `reserve` remains a separate, fallible operation.
- `UInt` rules out negative initial stock. If `n` is an `Int`, reject
  `Desk(seats: n)`. Check the conversion explicitly; don't change
  the result type of `Desk` depending on whether the value is a literal.
  `book` still accepts a signed request so it can distinguish invalid
  groups from sold-out trips. That conversion is a cost of this design.

```text
import sales.Desk

enum ConfigError { NegativeSeats }

fn configured(seats: Int) -> Result[Desk, ConfigError] {
    if let Some(count) = UInt.exact(seats) {
        return Ok(Desk(seats: count))
    }
    Err(.NegativeSeats)
}
```

A relationship such as minimum capacity not exceeding maximum requires
validation of **both** inputs. Don't export a raw pair constructor and
hope callers use the validator. Keep the representation inaccessible and
publish a checked operation. `private` keeps field access and the raw
constructor inside the module.

```text
pub struct Limits private { minimum: UInt, maximum: UInt }
pub enum Error { Reversed }

pub fn limits(minimum: UInt, maximum: UInt) -> Result[Limits, Error] {
    if maximum < minimum { return Err(.Reversed) }
    Ok(Limits(minimum, maximum))
}
```

An importer calling `Limits(8, 2)` should see “The field constructor is
private to this module. Use `limits(minimum: 8, maximum: 2)` and handle
`Reversed`.” The defining module is trusted to preserve the invariant.
Prefer this to an extra public default that invents plausible bounds.

## What doesn't belong in `T(...)`?

`File.open(path)?` acquires a resource. `Image.decode(bytes)?` interprets
input. Keep those operations named. A function taking an existing owner
must say whether failure returns it or destroys it. Neither moving the
value into its final storage nor omitting `.new` answers that question.
The [resource controls](../comparisons.md#does-a-default-protect-the-retry-table)
show both outcomes. No guarantee of direct placement for every Vero type
follows from the call syntax.

A generic algorithm doesn't get to call `T()` merely because it knows
`T`. Pass a value when it needs one, or a producer when it needs fresh
ones. For example, `make: fn() -> T` promises a value, while
`make: fn() -> Result[T, E]` also asks the caller to handle failure.
Neither requires every type to have an empty state.

## Should the lock disappear too?

If every caller needs shared access, a `BookingDesk` can own a mutex
and expose `desk.submit(order)`. Put that choice in one module, not in every
handler. This wrapper doesn't repeat the booking logic:

```text
// shared_sales
import sales.{Desk, Order, Reply, book}
import std.sync.{Mutex, with_lock}

pub struct BookingDesk(seats: UInt): Share {
    state: Mutex[Desk] = Mutex(Desk(seats: seats))
}

pub fn submit(self: BookingDesk, order: Order) -> Reply {
    with_lock(self.state, |desk| book(mut desk, order))
}
```

```text
import shared_sales.BookingDesk
import fixture.serve_orders

fn main() {
    let desk = BookingDesk(seats: 1)
    serve_orders(|order| desk.submit(order))?
}
```

Use the wrapper when it keeps a critical section consistent across
handlers. For one handler it adds a type and a forwarding method to hide
one lock. A local counter shouldn't pay for that choice. A process owner
additionally needs admission, reply and shutdown rules. The [two loopback implementations](../comparisons.md#who-got-the-last-seat)
produced the same replies but didn't have the same lifecycle. Keep the
choice visible where the service is assembled. Hide it from clients of
that service. Don't turn a value constructor into an implicit actor launch.
