# I/O, queries and buffering

[Standard library](README.md) · [`std.io`](#stdio) · [`std.query`](#stdquery) · [`std.buffer`](#stdbuffer)

## `std.io`

```vero
pub enum IoError {
    Argument, Open, Read, TooLarge, Write, Cancelled, InvalidPath, Close,
    InvalidUtf8, Timeout, Sync, NotFound, PermissionDenied, AlreadyExists,
    BrokenPipe, TimedOut, InvalidInput, UnexpectedEof, Allocation, Flush
}

pub trait Read {
    type Error: Storable
    fn read(mut self, mut buf: [u8]) -> int ! Self.Error
}

pub enum ReadExactError[E] { UnexpectedEof, Read(E) }
fn read_exact[R: Read](mut reader: R, mut buf: [u8]) -> ! ReadExactError[R.Error]
fn read_exact_recover[R: Read](mut source: R, mut dst: [u8]) -> ! (ReadExactError[R.Error], view mut [u8]) from dst

pub trait Write {
    type Error: Storable
    fn write_all(mut self, input: [u8]) -> void ! Self.Error
}

pub trait Output: Write {
    fn flush(mut self) -> void ! Self.Error
}

pub trait ProgressWrite {
    type Error: Storable
    fn write_some(mut self, input: [u8]) -> (int, Result[void, Self.Error])
}
```

`Read` fills an initialized byte buffer and reports a count in
`0..=buf.len()`. A short read is not an error. Zero on a nonempty offer
means EOF. The suffix beyond the count stays untouched. A failed `read`
delivers no additional usable bytes. Don't inspect the offered buffer to
infer progress. A source that supports resumption must preserve the next
logical byte, even if its underlying offset has changed.

`File`, `Stdin`, `TcpStream` and `TcpReader` implement `Read` with
`Error = IoError`. Use the same `reader.read(mut buf)` call on a concrete
reader or a generic `R: Read`. Implement `Read` on other sources to use
`read_exact`, `read_exact_recover` or
[`buffer.Reader`](#stdbuffer).

`read_exact` retries positive short reads on the unfilled suffix. It
skips empty requests, traps on invalid counts and returns `UnexpectedEof`
if zero arrives too soon. Other failures return `Read(e)` with the original
reader error. For example, `Read(IoError.UnexpectedEof)` came from the
source rather than a zero count. The operation allocates no temporary
buffer and does not undo earlier reads. A prefix can already be in
`buf` when the operation fails.

`read_exact_recover` follows the same rules but pairs either error with
an exclusive view of the unfilled suffix. Only successful reads advance
that boundary. If the error is retryable, pass the suffix to
`read_exact_recover` on the same live reader. Finish using the suffix
before accessing `dst` again. Neither helper allocates, retries errors
or rewinds.

Use the same call on a file, a socket or a buffered reader:

```vero
import std.io.{Read, ReadExactError, read_exact}

pub fn frame[R: Read](mut input: R) -> Array[u8, 2] ! ReadExactError[R.Error] {
    var bytes: Array[u8, 2] = [0; 2]
    read_exact(mut input, mut bytes)?
    return bytes
}
```

File constructors, `File.seek`, whole-file reads and non-atomic writes,
metadata queries, directory opens and changes, `fs.rename`, nonblocking
socket transfers and child stdin writes report recognized OS failures as
`NotFound`, `PermissionDenied`, `AlreadyExists`, `BrokenPipe`, `TimedOut`,
`InvalidInput` or `UnexpectedEof`. Unclassified errors retain the operation
category (`Open`, `Read` or `Write`).
`TimedOut` denotes an OS timeout, distinct from the command deadline
`Timeout`. `Allocation` reports recoverable allocation refusal, for example
when growing a child output capture. `Flush` is available to buffered
implementations; unbuffered standard outputs retain their `Write` errors.

`Write.Error` and `ProgressWrite.Error` are independent storage-eligible
types (carrying no scoped view dependency on the writer), so a `Write`
can supply the error type for the `TextSink` used by `print` and
`ProgressWrite` can store its error in `ProgressError.Write`.
`write_all` accepts the whole request on success. Failure may leave
some or all of the input accepted. Input loans end with the call,
including on failure. `flush` advances buffered output to the
writer's declared completion boundary. A durability operation has
its own explicit contract.

### Blocking I/O

In a hosted task, blocking file and directory operations and standard
input reads park the calling fiber while a bounded pool of workers
performs the I/O. Outside a fiber these calls run inline, even in the
body of a scope on the main thread.

For cancellable requests, scope cancellation or a deadline can win
**before a worker claims the request**. The call then returns
`IoError.Cancelled` without performing that request. A cancelled cursor
step consumes no input. Once claimed, the operation runs to completion
and reports its actual result. Cancellation cannot interrupt a running
read from a FIFO or undo earlier writes. A deadline therefore does not
bound the wait for scope exit.

Fallible file and directory requests and standard input reads are
cancellable while queued. Boolean filesystem probes and mandatory
cleanup such as explicit or implicit close are not. Local operations
such as flushing an unbuffered file do not queue work.

When all workers are busy at the pool limit, requests wait. If the pool
tries to start a worker and the host refuses, the unstarted request
returns `IoError.Allocation` or, for a boolean probe, `false`. A refused
cursor step consumes no input. Mandatory cleanup instead runs on the
calling thread if a worker cannot start. This can block that thread, but
does not abandon an open file or child process.

### Exact write progress

`write_some` returns the length of the contiguous prefix accepted from
this offer, on either outcome. Success can be short. Draining previous
buffered output adds nothing to the count. Acceptance may mean buffering.
The count must be in `0..=input.len()`.

For one offer, use `let (accepted, outcome) = sink.write_some(bytes)`.
Advance any retry cursor by `accepted` before handling `outcome`, even
when the writer reports an error. For a complete write, use `write_all`
if you can abandon the output on failure, or `write_all_progress` if you
need to know how much was accepted.

```vero
@derive(Debug)
pub enum ProgressError[E] { NoProgress, Write(E) }

fn write_all_progress[W: ProgressWrite](mut w: W, bytes: [u8]) -> int ! (ProgressError[W.Error], int)
fn write_all_recover[W: ProgressWrite](mut sink: W, bytes: [u8]) -> ! (ProgressError[W.Error], view [u8]) from bytes
```

`ProgressError[E]` implements `Debug` when `E: Debug`.
`write_all_progress` skips empty offers and retries the remaining suffix
after positive short success. It traps on an out-of-range count before
using it as a position. It returns the total accepted byte count on
success. On a sink error it fails with `(.Write(err), accepted_prefix)`,
including any bytes accepted in the failed offer, even if that offer
was fully accepted. Zero progress on a nonempty successful offer fails
with `(.NoProgress, accepted_prefix)`.
No flush or rollback occurs. When retry is supported, resume with
the unaccepted suffix and the writer's actual state. The [retry logic](../../stdlib/io.vro)
calls `write_some` once per round without copying or allocating.

`write_all_recover` uses the same loop but returns `()` on success and
pairs either error with a shared view of the unaccepted bytes instead of
a count. `.NoProgress` leaves the current offer intact. `.Write(e)` can
come with an empty suffix: handle the error even then. Retry only a known
retryable failure on the same live writer, passing the returned suffix.
The view keeps the input borrowed; it does not establish that retry is safe.

For a longer session, you can keep a byte cursor. This
[helper](../../tests/io.rs) advances it **before** propagating the error:

```vero
import std.io.{ProgressWrite, ProgressError, write_all_progress}

pub fn drain[W: ProgressWrite](mut sink: W, mut pending: view [u8]) -> ! ProgressError[W.Error] {
    let n = write_all_progress(mut sink, pending) catch (error, accepted) => {
        pending = pending[accepted..]
        fail error
    }
    pending = pending[n..]
}
```

After a recoverable error, call `drain(mut sink, mut pending)` again with
the same writer. The suffix can start inside a UTF-8 character, so keep
it as bytes. If the writer accepted everything and reported an error,
`pending` is empty. Handle the error; do not send the message again.

### Line sources

File and stdin line cursors implement [`Cursor[Result[Str, IoError]]`](collections.md#stdcollections).
Their step is `next(mut self) -> Result[Str, IoError]? from self`.

A successful step returns `Some(Ok(line))` or `None` at EOF. The line can
borrow the cursor; finish using it before advancing. A source defines
its own recovery position after an error.

### Standard streams

```vero
fn stdin() -> Stdin
fn stdout() -> Stdout
fn stderr() -> Stderr

# Stdin methods
fn read(mut self, mut buf: [u8]) -> int ! IoError
fn lines(take self, limit: uint? = None, crlf: bool = false) -> opaque Cursor[Result[Str, IoError]] from self
```

Use `for step in stdin().lines() { let line = step?; ... }` to propagate read errors.
`lines` consumes the input handle. To pause or recover, bind
`var cursor = stdin().lines()` and call `cursor.next()` directly.

These handles refer to the existing process streams; dropping them does
not close the descriptors. Reads and line traversal have the same
prefix, EOF, UTF-8, and read-ahead behavior as `File`. All `Stdin` handles
read from the same descriptor: avoid other reads when a line cursor is
holding unread buffered input. Standard input follows the
[blocking I/O rules](#blocking-io). Standard output and error write
directly on the calling thread and do not report scope cancellation.

`Stdout` and `Stderr` implement `TextSink`, `Write` and `Output` with
`IoError` as their error type. As with `print`, writes go directly to the OS
and retry interrupts. They may report `IoError.Write` after accepting a
prefix. On macOS and Linux, Vero executables ignore `SIGPIPE` so a broken
pipe can return `IoError.Write`. A [C-hosted library](system.md#stdenv)
leaves the host's signal disposition unchanged.

`flush` succeeds without further I/O because there is no Vero buffer; it
does not imply delivery or durability. Use [`std.buffer.Writer`](#writer)
to batch small writes.

## `std.query`

Use `max_by` to rank the remaining lines from a [line source](#line-sources)
(use `break` to stop at the first match).

```vero
enum QueryError { Read(IoError), Save(AllocationError) }

fn max_by[S: Cursor[Result[Str, IoError]]](mut input: S, key: (Str) -> int,
    where: (Str) -> bool = |_| true) -> Text? ! QueryError
```

Print the first longest warning by byte length, only after a successful
scan. Omit `where:` to consider every line.

```vero
import std.io.stdin
import std.query.max_by

fn main() {
    var input = stdin().lines()
    let best = max_by(mut input, |line| line.len(), where: |line| line.starts_with("WARN "))?
    if let Some(line) = best { print(line.str())? }
}
```

To keep the cursor after an error, bind `var input = stdin().lines()`
and pass `mut input`. On this cursor, `Read(.InvalidUtf8)` consumes one
malformed record. Calling `max_by` again ranks only the remaining input.
To skip bad records **without losing the earlier winner**, keep the
winner outside the call to `next()` and continue only on `.InvalidUtf8`.
`.TooLarge` and `.Read` end the stream: the cursor reports the error once,
then returns `None`.
A generic `Cursor[Result[Str, IoError]]` need not advance on any error, even `.InvalidUtf8`.

The predicate runs once per line, then the key once per match. The
first match wins even with a negative score or an empty line. Only a
strict improvement replaces it. `None` means no match. The query reuses
a builder, copying each winner before the next read. Returned text
doesn't borrow the source.

`Read` forwards a source failure; see [file cursor recovery](files.md#stdfs).
`Save` means the source delivered the line but the builder couldn't
keep it. The query stops without reading again. Neither failure returns
a partial winner or rewinds the cursor.

## `std.buffer`

Both adapters take the inner value, including any dependencies it
already carries. A `Reader[TcpStream]` owns the stream. A
`Reader[TcpReader]` owns only the read direction and its buffer; the
stream remains borrowed. The other direction can write concurrently.
The same rule applies to `Writer[TcpWriter]`. Finish with both directions
before closing or moving the stream.

`Reader[R]` is `Storable` when `R` is, and `Writer[W]` when `W` is.
Recovering or extracting the inner value preserves its dependencies,
including on allocation or drain failure.

### Reader

```vero
# Reader[R] for R: Read
fn new(take inner: R, capacity: int) -> Self ! AllocationError from value inner
fn new_recover(take inner: R, capacity: int) -> Self ! (AllocationError, R) from value inner
fn read(mut self, mut buf: [u8]) -> int ! R.Error
fn read_line(mut self, mut buf: [u8]) -> int ! R.Error
fn fill(mut self) -> view [u8] ! R.Error from self
fn consume(mut self, n: int) -> void
fn into_inner(take self) -> R from value self
```

`Reader` owns its input and an initialized byte buffer. It implements
`Read` with the inner error type. Construction traps on negative capacity;
on allocation refusal `new` drops the input and reports `AllocationError`.
`new_recover` returns the original reader with the error. The wrapper
never allocates after construction. `read` serves
buffered bytes first. When empty it can read directly into an offer at
least as large as the buffer. A zero capacity disables read-ahead.

Use `fill` to inspect unread bytes without copying. It requires positive
capacity and traps at zero. If the buffer is empty, it makes one read;
it does not wait for a full buffer. An empty result means EOF. Otherwise
repeated calls return the same bytes until you advance the reader.
Finish using the view before calling `consume(n)` to discard an inspected
prefix, or before any other mutable use of the reader. `consume` never
reads and traps if `n` is negative or exceeds the unread length.

`read_line` copies raw bytes through LF inclusive, up to EOF or until the
caller buffer fills, whichever comes first. It does not decode UTF-8 or
strip CR. Continue a long line with another call. Both operations return
zero for an empty offer without reading. With nonempty storage zero means
EOF. If a refill fails before any bytes are copied, `read_line` returns
the error immediately. After copying a prefix it returns the byte count
instead. The next `fill`, nonempty `read` or nonempty `read_line` reports that error once,
without touching the destination or reading more input. Empty requests
leave it pending. Further reads depend on the inner reader’s recovery
contract. `into_inner` discards unread buffered bytes and any pending
error, leaving the input at its read-ahead position.

### Writer

[Writer](../../stdlib/buffer.vro) owns a `W: Write` and a
fixed-capacity byte buffer. It implements `Write` and `TextSink` with
`Error = W.Error`; `write_str` forwards UTF-8 bytes to `write_all`.
When `W: Output`, it also implements `Output`. When `W: ProgressWrite`,
it also implements `ProgressWrite`; progress-aware `write_some` drains
pending bytes through the inner writer and retains only an unaccepted
suffix on failure.

For command output, `buffer.stdout(capacity: int = 8192)` returns
`Result[Writer[Stdout], AllocationError]`. It obtains the process handle itself,
so there is no caller-owned writer to return on refusal. Each call creates
a separate buffer. Flush it before switching to direct output.

```vero
import std.buffer
import std.io.Output

fn main() {
    var out = buffer.stdout()?
    print("first", to: mut out)?
    print("second", to: mut out)?
    out.flush()?
}
```

Output:

```text
first
second
```

- `Writer.new(take inner, capacity)` reserves space once, in
  bytes. Negative capacity traps. Zero passes nonempty writes straight
  through. On refusal `new` drops the writer and reports `AllocationError`.
  `new_recover` returns `(AllocationError, W)` with the original writer.
- `write_all` ignores empty input. If the next offer will not fit, it
  drains pending bytes first. It sends offers at least as large as the
  capacity directly to the inner writer and copies smaller ones into
  the buffer. The buffer never grows. Success can mean buffered acceptance,
  so a later operation may report an earlier write's failure.
- `ProgressWrite.write_some` buffers any offer that fits and returns its
  byte count as accepted. Unlike `write_all`, this includes a full-capacity
  offer to an empty buffer. If the offer won't fit, it first drains pending
  bytes through `write_all_progress`, then forwards offers at least as large
  as the capacity to the inner `write_some` and buffers smaller ones.
  During the drain, short writes advance a view of the buffer.
  A complete drain clears it; a stopped drain moves the remaining suffix
  to the front at most once.
  The returned count covers only the current offer; draining previously
  buffered bytes adds nothing to it. If the inner writer fails during a
  drain, the wrapper retains the unaccepted buffered suffix and returns
  `(0, Err)` for the new offer. An inner call that succeeds with zero
  progress similarly returns `(0, Ok(()))` without discarding pending
  bytes, which `write_all_progress` reports as `.NoProgress`.
- `flush()` drains the buffer and then calls the inner output's `flush()`.
  Flush before waiting for a peer that needs this output. Other handles,
  including stderr, are not synchronized with this buffer.
- `into_inner(take self) -> W ! (W.Error, W)` drains this layer only,
  returning the inner writer on either outcome. It does not flush the
  inner writer, sync a file or close it. `discard(take self) -> W` returns
  the writer without sending pending bytes. Dropping the wrapper discards
  pending bytes and drops the inner writer normally; it never tries to
  write or flush them.

A failed `Write.write_all` drain discards the offered buffer, including
any unaccepted suffix. It does not forward a waiting new offer or call
the inner `flush`. The inner writer may have accepted an unknown prefix.
The wrapper never retries those bytes, and continuing cannot restore a
contiguous stream. Use [exact write progress](#exact-write-progress)
when recovery depends on the prefix length; on `Writer[W]` this requires
`W: ProgressWrite` and preserves the unaccepted suffix as described above.
