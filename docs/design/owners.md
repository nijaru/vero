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

## What if the last write fails?

Change the upload protocol to send a header and a payload on a dedicated
connection. The caller needs one result for the whole operation, not a
successful return from each append to a memory buffer.

```text
// protocol
import io.{Socket, OutputError, write_buffered, append_line}

pub fn reply(take socket: Socket, label: Str, payload: Str)
    -> Result[Unit, OutputError] {
    write_buffered(take socket, |out| {
        append_line(mut out, label)?
        append_line(mut out, payload)
    })
}
```

Here `append_line` accepts bytes into a writer. It does not promise a
flush. Keep [the command's `write_line`](candidate.md#when-the-caller-needs-to-recover)
for the common case where a single call should also check completion.

The proposed library call takes ownership of the connection. Its callback
has type `fn(mut Writer) -> Result[Unit, IoError]`. It runs once after
setup, synchronously. The writer cannot escape. A `?` in the callback
returns to the library, which still owns the final result.

| First failure | Remaining work | What the caller learns |
| --- | --- | --- |
| Buffer setup | Release the socket without invoking the callback | No output attempted. |
| Callback or writer | Discard unsent bytes and close | A prefix may already have escaped. |
| Final drain or flush | Close without retrying the suffix | Even the entire message may have arrived. |
| Close alone | No second close | Local completion failed after flush. |
| None | Nothing | Output passed the local flush and close checks. |

On callback success, drain the remaining bytes and check the underlying
flush before closing. A failed writer stays failed: catching an append
error cannot turn a later append or the enclosing operation into success.
An ordinary short write with a count and **no error** can advance the
cursor and continue. Once a failure is reported, cleanup must never write
more. This is not rollback. A buffer can fill long before the callback
returns.

`OutputError` keeps the first failure and its stage. If close also fails,
attach that error as secondary information rather than replacing the first.
The command reporter displays both. Neither error borrows the writer.
The library consumes the socket even on failure. It cannot promise peer
processing, and flushing a file would not promise durable storage either.

### Can the callback recover by writing a fallback?

A protocol helper might try to replace a failed line on the same socket:

```text
import io.{Writer, IoError, append_line}

fn label(mut out: Writer, name: Str) -> Result[Unit, IoError] {
    match append_line(mut out, name) {
        Ok(()) => Ok(())
        Err(e) => append_line(mut out, "unknown")
    }
}
```

This parses, but it is not a recovery strategy. If the first append
reaches the sink and fails, the second returns the original writer error
without sending `unknown`. If the line fits in memory, the append may
succeed and the failure may surface only after the callback returns.
Choose a replacement for invalid input **before** writing. A writer error
does not establish that the peer received nothing.

Keep the first sink error on the writer, not in a flag the caller must
remember to return. The callback gets no operation to clear it or access
the underlying socket. Returning success cannot erase that error.
Propagating the same failure through `?` reports it once. If the callback
returns a distinct failure after the writer failed, keep it as additional
context before any close error. Record when the library observed the
failure, but do not promise which append triggered it. The [boundary
controls](../comparisons.md#when-does-the-writer-see-the-first-failure)
show why even a known buffer size cannot provide that promise across
implementations.

A manual `finish(take writer)?` is tempting, but an earlier `?` can skip
it. Flushing from a destructor can hide an error or send data after the
caller decided to stop. The [buffered output controls](../comparisons.md#can-cleanup-write-after-an-error)
show both problems. This case only needs an ordinary scoped callback,
not a new language construct for cleanup.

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
