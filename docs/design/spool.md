# Submit once, recover only on refusal

A print queue accepts at most 65,536 bytes per batch. The client enforces
that queue rule while reading, before it attempts submission. Send it to the primary spooler. If
that queue is full, write the same bytes to a local spool instead. If the
primary accepted the batch but its acknowledgement failed, report that
uncertainty. Never send a second copy just because an I/O operation failed.

## Client

```text
import jobs.{read_batch, save, ReadError, IoError}
import primary.submit

enum Problem { Input(ReadError), Unconfirmed(IoError), Local(IoError) }

fn main() -> Result[Unit, Problem] {
    let batch = read_batch(limit: 65536).map_error(.Input)?
    match submit(take batch) {
        Accepted => Ok(())
        Full(back) => save(take back).map_error(.Local)
        Unconfirmed(e) => Err(.Unconfirmed(take e))
    }
}
```

This command needs to distinguish an unconfirmed print from a local save
failure, even when both carry `IoError`. That is why it names stages.
The queue limit is an admission rule, not a buffer size.

`read_batch` returns one owned `Batch` or fails before submission. `save`
consumes a batch and returns `Result[Unit, IoError]`. Even a local failure
may leave a prefix on disk. Report it without trying the primary again.
No branch needs a second batch buffer.

## Primary module

```text
import jobs.{Batch, IoError}
import transport.{reserve, send}

pub enum Outcome { Accepted, Full(Batch), Unconfirmed(IoError) }

pub fn submit(take batch: Batch) -> Outcome {
    match reserve() {
        None => .Full(take batch)
        Some(slot) => match send(take slot, take batch) {
            Ok(()) => .Accepted
            Err(e) => .Unconfirmed(take e)
        }
    }
}
```

`reserve() -> Slot?` either reserves one place or reports full before any
submission. `send(take slot: Slot, take batch: Batch) -> Result[Unit, IoError]`
uses that place exactly once. Success means acknowledged admission, not
printing. After handoff an error does not tell the client whether admission
happened. The transport owns cleanup. This example assumes a local capacity
check with no other refusal modes.

## What the interface must tell us

- Match a fresh outcome directly. To consume a named outcome write
  `match take outcome`. Move the active payload into its arm, without a
  clone. A read-only match cannot move out an owned batch. Check every
  variant. Unused owners are cleaned up on arm exit, including on `?`.
- `save(take batch)` in the `Full` arm fails: **`batch` moved at `submit`;
  use `back` from `Full`**. This remains true if the primary never looked at
  the bytes. In `Unconfirmed` there is no batch to recover. A signature
  cannot prove the primary sent nothing on `Full` or returned the original
  allocation. Those are library promises to test, not properties of `take`.
- Change the transport to reject oversized jobs before admission. Add
  `TooLarge(Batch)` to the public enum. The old client must fail at its
  match, not silently spill a job that violates a size policy. A private
  queue change preserving all three outcomes needs no caller edit.

## What the queue controls showed

Rust and Go each ran four cases with a one-place queue and a 65,536-byte
batch: empty or full, with or without a simulated lost acknowledgement.
On refusal the fallback held the original buffer. After admission the queue
held it, and the fallback stayed empty even when acknowledgement failed.

Rust rejected reuse of the submitted variable and an old match missing a
new outcome. Go needed no returned buffer on refusal: the caller still had
its slice. That same alias let a later caller write change the queued bytes
after success, even in a single thread. This is the reason to consume the
batch, independent of scheduling. These were in-memory controls, not tests
of disk durability, network failure or Vero execution.

Now let the client reopen the invoice after `Unconfirmed`. In the
Rust control the first submission occupied the only queue slot but
lost its acknowledgement. A second submission of freshly read bytes
returned `Full(back)`, so the fallback took them. The queue and the
fallback now **both had the invoice**. No moved variable was reused.
Both attempts individually obeyed the [fallback rule](../comparisons.md#can-the-client-prove-it-never-replays-a-job).

This is why the command stops on `Unconfirmed`. The [booking client](booking-service.md#show-one-attempt-to-the-buyer)
can repeat the same order because the desk remembers it. Adding a
job number to the batch without an admission check that remembers
earlier jobs wouldn't give the spooler that property.

## Cancel a pending submission

Now let the operator stop the job. A full queue still permits local fallback.
A stopped submission also returns the original batch, but the operator asked
us **not** to print it. This client drops it and reports cancellation. A
caller with a draft editor could instead put it back in the editor.

```text
import jobs.{Batch, IoError, save}
import primary.submit
import std.task.Stop

enum Failure { Cancelled, Unconfirmed(IoError), Local(IoError) }

fn print_job(take batch: Batch, stop: Stop) -> Result[Unit, Failure] {
    let outcome = submit(take batch, stop)
    match take outcome {
        Accepted => Ok(())
        Full(back) => save(take back).map_error(.Local)
        Stopped(back) => Err(.Cancelled)
        Unconfirmed(e) => Err(.Unconfirmed(take e))
    }
}
```

The revised `submit(take batch: Batch, stop: Stop) -> Outcome` adds
`Stopped(Batch)`. `Stop` is a read-only handle to a shared cancellation
request, not an exception or an instruction to unwind. It applies to
submission, not to a later local save. Check it before trying for capacity.
If already observed, return `Stopped` even when full. Otherwise the capacity
attempt decides between `Full` and handoff. Do not suspend between checking
capacity and claiming it. Once handed off, interruption while waiting for
confirmation returns `Unconfirmed`; a recorded acknowledgement wins over a
later stop. Never replace a settled outcome with a generic cancellation error.

Check the producer and consumer separately. A client that drops every
refusal never duplicates a job, yet fails its fallback promise. A primary
that reports a stop as full can cause a correct client to print a cancelled
job. The [Bend 2 comparison](../comparisons.md#which-mistakes-did-bend-2-catch)
tests both mistakes. Neither requires violating a move rule.

A stop request can arrive **before handoff** yet miss the check. Only the
settled outcome permits reuse. Keep the caller waiting for that outcome,
not for the printing itself. Racing a timer against submission and abandoning
the losing operation would discard the very answer the caller needs.
[Swift and C++ controls](../comparisons.md#cancel-a-queue-submission) force
this race. A stronger guarantee that no job enters after a stop is acknowledged
would require serializing closure of admission with claiming the slot. That is
a different service contract, not a property of a cancellation flag.

## Why not just propagate the error?

With `Result[Unit, IoError]`, even knowing *which* write failed cannot
recover the batch. Keeping it alive by borrowing instead works for a
synchronous writer, but a queue retaining the bytes after return then needs
a copy or shared ownership. Reserving in the client avoids the move on
refusal but exposes a capacity token, cancellation and cleanup to every
caller. Immutable shared batches avoid moving the last handle; they still
need an explicit indication of whether fallback is safe.

`Result[Unit, Refusal]` with `Full(Batch)` and `Unconfirmed(IoError)` inside
`Refusal` can encode the same states. But treating both as refusals invites
an incorrect retry, and the only caller must inspect both layers. Use a flat
outcome here. Keep `Result` and exact `?` for the surrounding reads and writes.
No implicit rollback, special retry operator or new ownership mode.
