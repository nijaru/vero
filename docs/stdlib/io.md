# I/O, queries and buffering

[Standard library](../stdlib.md) · [`std.io`](#stdio) · [`std.query`](#stdquery) · [`std.buffer`](#stdbuffer)

## `std.io`

```vero
pub enum IoError {
    Argument, Open, Read, TooLarge, Write, Cancelled, InvalidPath, Close,
    InvalidUtf8, Timeout, Sync, NotFound, PermissionDenied, AlreadyExists,
    BrokenPipe, TimedOut, InvalidInput, UnexpectedEof, Allocation, Flush
}

pub trait Read {
    type Error: Storable
    fn read(mut self, mut buf: MutSpan[u8]) -> int ! Self.Error
}

pub enum ReadExactError[E] { UnexpectedEof, Read(E) }
fn read_exact[R: Read](mut reader: R, mut buf: MutSpan[u8]) -> ! ReadExactError[R.Error]

pub trait Write {
    type Error: Storable
    fn write_all(mut self, input: Span[u8]) -> void ! Self.Error
}

pub trait Output: Write {
    fn flush(mut self) -> void ! Self.Error
}

pub trait ProgressWrite {
    type Error: Storable
    fn write_some(mut self, input: Span[u8]) -> (int, Result[void, Self.Error])
    fn write_progress(mut self, bytes: Span[u8]) -> int ! Self.Error
}
```

`Read` fills an initialized byte buffer and reports a count in
`0..=buf.len()`. A short read is not an error. Zero on a nonempty offer
means EOF. The suffix beyond the count stays untouched. `File`, `Stdin`
and `TcpStream` implement `Read` with `Error = IoError`. Use the same
`reader.read(mut buf)` call on a concrete reader or a generic `R: Read`.
Implement `Read` on other sources to use `read_exact` and
[`buffer.Reader`](#stdbuffer).

`read_exact` retries positive short reads on the unfilled suffix. It
skips empty requests, traps on invalid counts and returns `UnexpectedEof`
if zero arrives too soon. Other failures return `Read(e)` with the original
reader error. For example, `Read(IoError.UnexpectedEof)` came from the
source rather than a zero count. The operation allocates no temporary
buffer and does not undo earlier reads. A prefix can already be in
`buf` when the operation fails.

Use the same call on a file, a socket or a buffered reader:

```vero
import std.io.{Read, ReadExactError, read_exact}

pub fn frame[R: Read](mut input: R) -> Array[u8, 2] ! ReadExactError[R.Error] {
    var bytes: Array[u8, 2] = [0; 2]
    read_exact(mut input, mut bytes)?
    bytes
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

Blocking filesystem operations (open, read, write, flush, sync, metadata,
and directory calls) run synchronously and are not cancellation-aware.
Scope cancellation and deadlines do not interrupt them. For example,
reading a FIFO with no writer can block until the operation completes or
fails.

`Write.Error` and `ProgressWrite.Error` are independent storage-eligible
types (carrying no scoped view dependency on the writer), so a `Write`
can supply the error type for the `TextSink` used by `print` and
`ProgressWrite` can store its error in `ProgressError.Write`.
`write_all` accepts the whole request on success. Failure may leave
some or all of the input accepted. Input loans end with the call,
including on failure. `flush` advances buffered output to the
writer's declared completion boundary. A durability operation has
its own explicit contract.

### Exact write progress

`write_some` returns the length of the contiguous prefix accepted from
this offer, on either outcome. Success can be short. Draining previous
buffered output adds nothing to the count. Acceptance may mean buffering.
The count must be in `0..=input.len()`.

`write_progress` defaults to one `write_some` call. It returns the
accepted count on success and propagates the writer error on failure.
A successful count is in `0..=bytes.len()`.
On either outcome a prefix may already have been accepted. Use
`write_some` to recover the prefix length on failure.

```vero
@derive(Debug)
pub enum ProgressError[E] { NoProgress, Write(E) }

fn write_all_progress[W: ProgressWrite](mut w: W, bytes: Span[u8]) -> int ! (ProgressError[W.Error], int)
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
the unaccepted suffix and the writer's actual state. The [retry loop](../../stdlib/io.vro)
calls `write_some` once per round without copying or allocating.

If the caller only needs to know what remains, keep a byte cursor. This
[helper](../../tests/io.rs) advances it **before** propagating the error:

```vero
import std.io.{ProgressWrite, ProgressError, write_all_progress}

pub fn drain[W: ProgressWrite](mut sink: W, mut pending: Span[u8]) -> ! ProgressError[W.Error] {
    let n = write_all_progress(mut sink, pending) catch (error, accepted) => {
        pending = pending.slice(accepted..)
        fail error
    }
    pending = pending.slice(n..)
}
```

After a recoverable error, call `drain(mut sink, mut pending)` again with
the same writer. The suffix can start inside a UTF-8 character, so keep
it as bytes. If the writer accepted everything and reported an error,
`pending` is empty. Handle the error; do not send the message again.

### Line sources

```vero
trait LineSource {
    fn next(mut self) -> Str? ! IoError from self
}
```

A successful step returns `Some(line)` or `None` at EOF. The line can
borrow the cursor; finish using it before advancing. A source defines
its own recovery position after an error. File and stdin cursors
implement both `LineSource` and `EachStream[Str, IoError]`, sharing one
position across pull and visit calls. A visitor alone cannot implement
a resumable pull step.

### Standard streams

```vero
fn stdin() -> Stdin
fn stdout() -> Stdout
fn stderr() -> Stderr

# Stdin methods
fn read(mut self, mut buf: MutSpan[u8]) -> int ! IoError
fn lines(take self, limit: uint? = None, crlf: bool = false) -> opaque EachStream[Str, IoError]
```

Use `for line? in stdin().lines() { ... }` to propagate read errors.
`lines` consumes the input handle. To pause or recover, bind
`var cursor = stdin().lines()` and call `cursor.next()` directly.
The cursor has the same pull and visit operations as a file cursor.

These handles refer to the existing process streams; dropping them does
not close the descriptors. Reads and line traversal have the same
prefix, EOF, UTF-8, and read-ahead behavior as `File`. All `Stdin` handles
read from the same descriptor: avoid other reads while a line cursor is
holding unread buffered input. Standard stream I/O can block the calling
worker; it does not park a fiber or report scope cancellation.

`Stdout` and `Stderr` implement `TextSink`, `Write` and `Output` with
`IoError` as their error type. As with `print`, writes go directly to the OS
and retry interrupts. They may report `IoError.Write` after accepting a
prefix. `flush` succeeds without further I/O because there is no Vero
buffer; it does not imply delivery or durability. Use [`std.buffer.Writer`](#stdbuffer) to batch small writes.

## `std.query`

Both queries accept a [line source](#line-sources). Use `find` to stop
at the first match and `max_by` to rank the whole remaining input.

```vero
fn find[S: LineSource](mut input: S, matches: (Str) -> bool) -> Str? ! IoError from input
```

`find` tests each line once in input order. It returns `None` at EOF and
forwards the first read error. A match borrows the cursor; the next
read starts immediately after it, including any buffered lines. Save
only what you need across that read. Here the first line needs a copy,
but the second does not:

```vero
import std.io.stdin
import std.query.find

fn warning(line: Str) -> bool { line.starts_with("WARN ") }

fn main() {
    var input = stdin().lines()
    let Some(line) = find(mut input, warning)? else { return }
    let first = Text.from(line)
    let Some(second) = find(mut input, warning)? else { return }
    print(first.str())?
    print(second)?
}
```

`Text.from` traps on allocation failure. Save `line.len()` instead if you
only need the size. Bind the cursor before keeping a match: a temporary
like `stdin().lines()` lasts only through the full expression. Unlike
the [visit helper](../spec/05-generics-and-traits.md#traversal-helpers)
`input.find(pred, visit_match)`, this query uses `next()` to borrow
from the cursor. The predicate cannot save its argument.

```vero
enum QueryError { Read(IoError), Save(AllocationError) }

fn max_by[S: LineSource](mut input: S, key: (Str) -> int,
    where: (Str) -> bool = |_| true) -> Text? ! QueryError
```

Print the first longest warning by byte length, only after a successful
scan. Omit `where:` to consider every line.

```vero
import std.io.stdin
import std.query.max_by

fn main() {
    let best = max_by(stdin().lines(), |line| line.len(), where: |line| line.starts_with("WARN "))?
    if let Some(line) = best { print(line.str())? }
}
```

To keep the cursor after an error, bind `var input = stdin().lines()`
and pass `mut input`. On this cursor, `Read(.InvalidUtf8)` consumes one
malformed record. Calling `max_by` again ranks only the remaining input.
To skip bad records **without losing the earlier winner**, keep the
winner outside the call to `next()` and continue only on `.InvalidUtf8`.
Stop on `.TooLarge` or `.Read`: either would repeat indefinitely.
A generic `LineSource` need not advance on any error, even `.InvalidUtf8`.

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

### Reader

```vero
# Reader[R] for R: Read + Storable
fn new(take inner: R, capacity: int) -> Self ! AllocationError
fn new_recover(take inner: R, capacity: int) -> Self ! (AllocationError, R)
fn read(mut self, mut buf: MutSpan[u8]) -> int ! R.Error
fn read_line(mut self, mut buf: MutSpan[u8]) -> int ! R.Error
fn into_inner(take self) -> R
```

`Reader` owns its input and an initialized byte buffer. It implements
`Read` with the inner error type. Construction traps on negative capacity;
on allocation refusal `new` drops the input and reports `AllocationError`.
`new_recover` returns the original reader with the error. The wrapper
never allocates after construction. `read` serves
buffered bytes first. When empty it can read directly into an offer at
least as large as the buffer. A zero capacity disables read-ahead.

`read_line` copies raw bytes through LF inclusive, up to EOF or until the
caller buffer fills, whichever comes first. It does not decode UTF-8 or
strip CR. Continue a long line with another call. Both operations return
zero for an empty offer without reading. With nonempty storage zero means
EOF. If a refill fails before any bytes are copied, `read_line` returns
the error immediately. After copying a prefix it returns the byte count
instead. The next nonempty `read` or `read_line` reports that error once,
without touching the destination or reading more input. Empty requests
leave it pending. Further reads depend on the inner reader’s recovery
contract. `into_inner` discards unread buffered bytes and any pending
error, leaving the input at its read-ahead position.

### Writer

[Writer](../../stdlib/buffer.vro) owns a storage-eligible `W: Write` and a
fixed-capacity byte buffer. It implements `Write` and `TextSink` with
`Error = W.Error`; `write_str` forwards UTF-8 bytes to `write_all`.
When `W: Output`, it also implements `Output`. When `W: ProgressWrite`,
it also implements `ProgressWrite`; progress-aware `write_some` drains
pending bytes through the inner writer and retains only an unaccepted
suffix on failure.

For command output, `buffer.stdout(capacity: int = 8192)` returns
`Writer[Stdout] ! AllocationError`. It obtains the process handle itself,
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
- `ProgressWrite.write_some` also buffers an offer that fits, and returns
  its byte count as accepted. Otherwise it drains pending bytes through
  `write_all_progress`. Short writes advance a view of the buffer.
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
