# Send a file without losing the connection

A client has already read the header of a file and opened a socket. Send
the remaining bytes on that connection. The fast path needs a large buffer.
If it won't fit, use a small buffer instead. Once any transfer starts, a
failure must reach the caller without a second attempt.

## Reserve before moving

```text
// transfer
import io.{Upload, IoError, stream, buffered}

pub fn send(take job: Upload, scratch: Arena) -> Result[Unit, IoError] {
    match scratch.bytes(65536) {
        None => stream(take job)
        Some(buffer) => buffered(take job, take buffer)
    }
}
```

```text
// client
import io.open_upload
import transfer.send

fn main() {
    let job = open_upload()?
    let scratch = Arena.bounded(bytes: 65536)?
    send(take job, scratch)?
}
```

`Upload` owns both handles. `open_upload` positions the file after its
header and connects to the peer. If connecting fails, the helper releases
the file. If arena creation fails, the caller releases the job and reports
the error. **Only a refused reservation in an existing arena** selects the
small-buffer path. In a fresh, empty arena of this size the reservation
fits. The same `send` also works late in a frame with little space left.

`scratch.bytes(n)` proposes a reservation of `n` zeroed bytes. On success
it returns a unique writable buffer handle backed by `scratch`. Moving
that handle transfers access, not the bytes. Its initialization costs a
write of `n` bytes; callers shouldn't have to reason about uninitialized
reads. On refusal it returns `None` without touching either endpoint.
`stream` uses a fixed small local buffer. Both routines consume the job,
finish using their buffers before returning and report I/O errors directly.
Neither routine needs to know how to reset the arena.

The reservation happens while `job` is still local. Exactly one arm moves
it. There is no recovery enum, no need to reconstruct a socket from its
address and no reason to put an open file in the arena. If the common case
is a single upload, call `stream(take job)?` directly. The arena only earns
its place when the application already budgets temporary storage.

## Change the ownership boundary

Now extract a provider that takes the job **before** it knows whether it
can accept it. A boolean or a storage error alone can no longer implement
the fallback. The caller has already given up both handles.

```text
// provider
import io.{Upload, IoError, buffered}

pub enum Attempt { Full(Upload), Sent, Failed(IoError) }

pub fn attempt(take job: Upload, scratch: Arena) -> Attempt {
    match scratch.bytes(65536) {
        None => .Full(take job)
        Some(buffer) => match buffered(take job, take buffer) {
            Ok(()) => .Sent
            Err(e) => .Failed(take e)
        }
    }
}
```

```text
// transfer
import provider.attempt
import io.{Upload, IoError, stream}

pub fn send(take job: Upload, scratch: Arena) -> Result[Unit, IoError] {
    match attempt(take job, scratch) {
        Full(back) => stream(take back)
        Sent => Ok(())
        Failed(e) => Err(take e)
    }
}
```

`Full` promises the same connection and file position, with no output
attempted. Reopening the path or reconnecting is observably different.
Reject `stream(take job)` in that arm: **`attempt` consumed `job`. Use
`back`, the owner returned by `Full`.** As in the [spooler](spool.md),
`Failed` may mean a prefix escaped. Closing the connection cannot undo it.
`Sent` means local completion, not remote processing.

## Who releases what?

For this draft, a live owner is released once at scope exit, including
an early `?`. Moving the value moves that obligation. Last read alone
does not trigger observable cleanup. Releasing a handle is not a substitute
for a checked finish or flush when the program needs to report its failure.
Neither result here borrows scratch. The caller can reset it before
reporting `IoError`. Changing that error to retain a scratch-backed detail
would change the public source contract and prevent that reset.

| Alternative | Consequence |
| --- | --- |
| Store the job in raw bump storage and forget it on reset | Reclaims memory but skips resource cleanup. Reject this even for a record that only indirectly owns a socket. |
| Return a scoped owning handle into the arena | Works if the handle destroys the job. Reset must wait through destruction, even after its last read. Moving the handle into an error moves that restriction too. |
| Register cleanup at reset | Keeps the peer waiting for EOF until reset unless the program releases early and cancels the registration. Requires tracking pending cleanup and its order. |
| Keep the job local and reserve only bytes | The peer can see EOF before reset. Only the buffer depends on the arena. |

The [reference experiment](../comparisons.md#does-reclaiming-memory-close-the-socket)
separates these events. Keep [frame storage](storage.md) restricted to
plain data for now. The [existing scoped handle](../specimens/request-arena/README.md)
is a viable alternative if an application actually needs stable placement
of a resource-owning object. This transfer doesn't.
