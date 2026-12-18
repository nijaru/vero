# Two customers want the last seat

The [counter](trips.md#print-before-the-next-sale) now serves one
advertised departure. It can stop searching the timetable. What it
can't do is call `book` again just because somebody missed the reply.

Start with one seat. Alice requests one seat and the service commits
her sale. Her connection closes before a reply arrives. Bob asks for
one seat and gets `full`. When Alice retries, she should see `booked 0`,
not `full`. The number means seats left **at her sale**.

## Give a request an identity

The client chooses an ID before sending. A retry repeats the ID and group
size. A different purchase needs a new ID. This example has one trusted
ID space per departure. In a multi-tenant service, scope the key to the
authenticated customer and departure; don't expose another customer's
result to anyone who guesses a number.

Here is the whole decision module. There are no threads or sockets in it.

```text
// sales
import std.map.{Map, set_copy}

pub struct Order { id: Int, group: Int }
pub enum Reply { Invalid, Full, Booked(UInt), Conflict, Busy }
struct Record { group: Int, reply: Reply }
pub struct Desk(seats: UInt): Send {
    free: UInt = seats,
    seen: Map[Int, Record] = Map()
}

fn decide(free: UInt, group: Int) -> Reply {
    if let Some(size) = UInt.exact(group) {
        if size == 0 { return .Invalid }
        if free < size { return .Full }
        var left = free
        left -= size
        return .Booked(left)
    }
    .Invalid
}

pub fn book(mut desk: Desk, order: Order) -> Reply {
    if let Some(old) = desk.seen.get_copy(order.id) {
        if old.group == order.group { return old.reply }
        return .Conflict
    }

    let reply = decide(desk.free, order.group)
    if let Err(error) = set_copy(mut desk.seen, order.id, Record(order.group, reply)) {
        return .Busy
    }
    if let Booked(left) = reply { desk.free = left }
    reply
}
```

The [constructor](construction.md) accepts a nonnegative count. The
signed request still permits an invalid group. `UInt.exact(group)`
returns `None` for a negative number, not a wrapped positive value. `Reply` and
`Record` contain only copyable scalar data. The [table update](names.md#give-one-rule-to-the-whole-table)
can refuse storage without changing the table. **Compute the new count
locally, save the decision, then assign the count.** That last assignment
cannot fail or suspend. The whole operation needs exclusive access. Using
the old mutating sale first and then trying to save its receipt could
lose the only evidence needed to answer a retry.

Save negative decisions too. Reusing a key with a different size returns
`Conflict` and leaves the original intact. `Busy` means this attempt
couldn't record a new key and sold nothing. Check for duplicates *before*
trying to allocate.

### Can the client start over after Busy?

**No. Keep the purchase ID and group until the purchase is resolved.**
`Busy` describes one attempt. It doesn't cancel another connection
or prove that a previous attempt won't sell a seat.

Start with two seats. Pause Alice's first request before it reaches
the desk. A second connection repeats her ID and receives `busy`.
Now let her third attempt book one seat, then release the first:

| Third attempt | Third reply | Delayed first reply | Bob asks for one seat |
| --- | --- | --- | --- |
| Same ID | `booked 1` | `booked 1` | `booked 0` |
| New ID | `booked 1` | `booked 0` | `full` |

[Both servers](../comparisons.md#who-got-the-last-seat) reproduced
the double purchase. Even a complete refusal on the second connection
didn't settle the first. If the client stops waiting, keep the pending
ID for reconciliation. Don't tell the user the purchase failed.

A complete `booked`, `invalid` or `full` line settles the matching
request for this desk. `conflict` means the ID already names a different
request; resolve that mismatch rather than silently allocating a new
ID. EOF before the terminating LF, a timeout or a failed render leaves
the caller without a complete decision. Retrying the same request can
**make** the sale if the earlier attempt never did. It isn't a
read-only status query.

## Show one attempt to the buyer

The checkout already holds the pending order. It sends one request
at a time. The transport's `exchange(order: Order)` returns
`Result[Reply, ContactError]`. It needs a complete, valid reply line
for `Ok`. It doesn't create an ID or retry. The screen operations
below update local state synchronously and cannot fail.

```text
import sales.{Order, Reply}
import transport.{exchange, ContactError}
import screen.{confirm, invalid, sold_out, check_order, busy}

fn update(order: Order) -> Result[Unit, ContactError] {
    match exchange(order)? {
        Booked(left) => confirm(order, left)
        Invalid => invalid(order)
        Full => sold_out(order)
        Conflict => check_order(order)
        Busy => busy(order)
    }
    Ok(())
}
```

Here `?` works because the client marked the purchase pending
**before** calling `update`. A contact error leaves it pending. The
host can show the error without clearing the order. `busy` keeps the
same order available to retry. `check_order` stops retries until the
ID mismatch is resolved. Only the first three arms settle the order.
`Ok(())` means the screen handled a reply, not that a seat was sold.

Change the requirement to overlapping attempts and this client needs
another rule: a late `Busy` mustn't overwrite a settled decision. Don't
add that state machine to the one-at-a-time caller.

[Two loopback cases](../comparisons.md#who-got-the-last-seat) gave the
client no complete line. One connection closed before the decision;
the other sent `booked 1` without its LF. After another buyer took a
seat, repeating the original ID either made the sale (`booked 0`) or
replayed it (`booked 1`). The client didn't have to guess which.
A [print job](spool.md#what-the-queue-controls-showed) has no such
identity guarantee.

## Put the socket outside the decision

For a single owner write `var desk = Desk(seats: 1)`, then
`book(mut desk, order)`. For overlapping
handlers the server needs one synchronized owner, not a shared mutable
closure. This paper client uses a line server instead of the [HTTP
fixture](candidate.md#which-calls-may-overlap) so the wire result is visible.

```text
// main
import sales.{Desk, Reply, book}
import std.sync.{Mutex, with_lock}
import std.text.text
import std.memory.StorageError
import fixture.serve_orders

fn render(reply: Reply) -> Result[Text, StorageError] {
    match reply {
        Invalid => Ok("invalid")
        Full => Ok("full")
        Booked(left) => text(f"booked {left}")
        Conflict => Ok("conflict")
        Busy => Ok("busy")
    }
}

fn main() {
    let desk = Mutex(Desk(seats: 1))
    serve_orders(|order| {
        let reply = with_lock(desk, |state| book(mut state, order))
        render(reply)
    })?
}
```

```text
fn with_lock[T: Send, R](self: Mutex[T], body: fn(mut T) -> R) -> R
```

`with_lock` takes a shared read of the mutex. It lends the protected
value exclusively to one synchronous call, then releases the lock before
returning the result. No `from` grants a loan of the protected state.
The desk's fields must be private to the sales module; its `Send`
promise covers the table too. A mutex may be shared because callers
cannot reach its contents without synchronization. The callback can
read this invocation's `order`; the server never stores that callback
for another request. Reject `book(mut desk, order)` on a
bare captured desk in a shared handler. Also reject returning a view of
`state.seen` from the locked call. Copy the small decision instead.

`serve_orders` supplies the transport only: read one decimal ID and group
per connection, reject malformed input before calling the handler, invoke
a shared handler once and send its successful text plus LF. A storage
error building a booked line in `render` closes this connection without a reply. It **cannot**
be converted to `Busy` because the sale may already stand. The server
owns the response through the write, never retries the handler and drains
handlers before returning. Production connection limits and deadlines
are [separate policies](candidate.md#a-service-that-records-a-decision-before-writing).

## What changes if one process owns the desk?

An Erlang owner receives an order and a private reply address. It looks
up the ID, constructs its next state, sends the decision to the connection
worker and processes the next message with that state. Only the worker
writes to the socket. A reply address distinguishes pending calls; it is
**not** the purchase ID. A retry from a new connection has a new address
but the same purchase ID.

[Both implementations](../comparisons.md#who-got-the-last-seat) let a
second sale complete while the first writer was paused. A lock around
lookup alone would permit two winners. A lock around the socket write
would let a slow client stall unrelated buyers. An owner that writes
each reply itself would have the same problem. The type checker can
protect the data; it doesn't choose the right critical section.

**Keep the synchronous decision and scoped lock for this application.**
It needs no mailbox, second failure boundary for dispatch, or new task
syntax. An owner can be a better fit if requests must pass through a
single ordered queue. Neither comparison establishes fairness, higher
throughput or a bound on waiting requests.

## How long does the promise last?

For the life of this desk, keep one record per distinct accepted ID,
including invalid groups and full departures. Space grows with attempts,
not seats sold. A deployment that must bound this state can close new
admission and still answer known IDs. Silently evicting old keys breaks
the promise. Restart loses both inventory and history. Durable bookings
would need a recoverable commit of both together. This is not an
exactly-once network or crash-recovery guarantee.
