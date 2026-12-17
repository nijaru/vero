# When can the print client keep the job?

The [spooler](spool.md) can refuse a job. The [input channel](completion.md)
needs a checked close. Combine them, then disconnect the queue **before**
it reserves a slot. The operator wants the original job back as a draft,
not a second print. A full queue still permits local fallback. Losing an
acknowledgement must never start another print.

## The application

The operator opens a channel for one job. Opening can fail before there's
anything to close. Once open, close must run even if reading fails. Show a
close error alongside the submission status. Displaying a notice and moving
a job into a pre-existing local or draft slot are infallible in this model.
Neither slot writes a file or claims durable delivery.

```text
import input.{open_input, read, close}
import queue.submit
import desk.{show_input, show_close, show_receipt, show_uncertain, spool_local, keep_draft}

fn main() {
    var channel = open_input()?
    let sent = read(mut channel).map(submit)
    let closed = close(take channel)

    if let Err(error) = closed { show_close(error) }
    match take sent {
        Err(error) => show_input(error)
        Ok(status) => match take status {
            Confirmed(receipt) => show_receipt(receipt)
            Full(job) => spool_local(take job)
            Offline(draft) => keep_draft(take draft)
            Unconfirmed(error) => show_uncertain(error)
        }
    }
}
```

`map` here means **apply one operation to a success**, not collect a
sequence. A failed read bypasses `submit`. A successful read transfers
the job directly to `submit`. The result is `Result[Submission, IoError]`.
The outer error can only be input failure. `Ok(Unconfirmed(...))` means
there is a submission status to inspect, not that delivery succeeded.
Neither a receipt nor the returned draft depends on the channel, so the
client can close it first. A change to borrow channel storage would make
that close invalid while `sent` is still needed.

That last match is the cost of two layers. Don't make every UI handle
them. If several clients have the same policy, move the match to a desk
operation. Do not flatten `Offline` and `Unconfirmed` into `IoError`:
one state owns the original job and the other cannot offer it.

## What the provider promises

```text
// queue
import input.Job
import transport.{reserve, send, Receipt, IoError}

pub struct Draft { job: Job, reason: IoError }
pub enum Submission { Confirmed(Receipt), Full(Job), Offline(Draft), Unconfirmed(IoError) }

pub fn submit(take job: Job) -> Submission {
    match reserve() {
        Err(error) => .Offline(Draft(take job, take error))
        Ok(place) => match take place {
            None => .Full(take job)
            Some(slot) => match send(take slot, take job) {
                Ok(receipt) => .Confirmed(take receipt)
                Err(error) => .Unconfirmed(take error)
            }
        }
    }
}
```

The same transport error can occur before or after handoff. Only
`reserve` can certify that no bytes were submitted. It returns a slot,
no slot, or an outage. After `send` consumes the job, a prefix or an
entire message may have escaped. The queue provider, not its callers,
knows where to draw this line. A type cannot by itself prove the provider
obeyed the handoff contract.

## A smaller interface than a new callback kind

```text
fn map[T, U, E](take self: Result[T, E], apply: fn(take T) -> U) -> Result[U, E]
```

The result is consumed. The callback is borrowed. Its **argument** is
transferred. Those are three independent facts. The implementation moves
the error through untouched, or invokes the callback once on the owned
payload. It needs no copy constraint on either job or submission. A
repeatable function can consume a different job each time. That doesn't
permit moving the same captured job out of a repeatable closure.

This also explains why `map` on a [borrowed sequence](compute.md#2-reuse-an-algorithm)
passes a read instead. The common operation is transforming values. Access
comes from the thing being transformed, not from the name `map`.

## Compare the direct-call model

Replace just the first three statements in `main` when `open_input`,
`read` and `close` throw checked errors instead of returning results:

```text
var channel = open_input()
let incoming = attempt { read(mut channel) }
let sent = map(take incoming, submit)
let closed = attempt { close(take channel) }
```

`submit` still returns a plain `Submission`. Inside the direct provider,
match `attempt { reserve() }` and `attempt { send(take slot, take job) }`
in place of the ordinary results. The desk logic is unchanged. The extra
captures aren't free simplification: this client needs to **keep** nearly
every outcome rather than leave on failure.

Why not `attempt { submit(read(mut channel)) }`? Today it produces the
same answer. Tomorrow a new throwing `submit` could be caught in that
block as well. If both throw `IoError`, the client could tell the operator
that reading failed after the printer received the job. Passing `submit`
to a nonthrowing `map` makes that edit fail at the call instead. In the
explicit model, changing `submit` to return a result would nest the value
and break the match on `Submission`. Neither model should flatten it.

## Choose by the edit

| Change | What the client must do |
| --- | --- |
| Queue goes offline before reservation | Keep the original job and reason as a draft. Do not use the full-queue fallback. |
| Acknowledgement is lost | Report uncertainty without a second submission. |
| Close fails after acknowledgement | Show the close problem and still show the receipt. |
| A new `Stopped(Job)` outcome appears | Reject the incomplete match. The provider can't choose the desk's policy. |
| Read fails before a job exists | Check close once, report the input failure and never contact the queue. |

The [separate-module control](../comparisons.md#can-a-repeatable-function-consume-a-job)
exercises these distinctions. For this workload, prefer the ordinary
result model. It needs no new error syntax, one-shot function type or
special forwarding rule. The important decision in **both** designs is
that `submit` returns a domain value, even though it performs fallible I/O.
That keeps the handoff decision in one module. The [counter and
dashboard](direct.md#change-one-caller) show why the working design
keeps the same return convention even for commands that only propagate.
