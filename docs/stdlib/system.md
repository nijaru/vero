# Networking, environment and processes

[Standard library](README.md) · [`std.net`](#stdnet) · [`std.env`](#stdenv) · [`std.process`](#stdprocess)

## `std.net`

These hosted APIs use numeric IPv4 and IPv6 endpoints. They do not
resolve hostnames. `SocketAddr` has `Copy`, `Clone`, `Equal`, `Hash`,
`Debug`, `Display`, `Send`, and `Share`. Equality distinguishes address
family, IP, port, and IPv6 scope ID. Display includes the port and
brackets an IPv6 address.

```vero
# SocketAddr
fn v4(a: u8, b: u8, c: u8, d: u8, port: u16) -> SocketAddr
fn parse(s: Str) -> SocketAddr ! IoError
fn port(self) -> u16

# TcpListener
fn bind(addr: SocketAddr) -> TcpListener ! IoError
fn local_addr(self) -> SocketAddr ! IoError
fn accept(self) -> (TcpStream, SocketAddr) ! IoError
fn close(mut self) -> void ! IoError

# TcpStream
fn connect(addr: SocketAddr) -> TcpStream ! IoError
fn local_addr(self) -> SocketAddr ! IoError
fn peer_addr(self) -> SocketAddr ! IoError
fn split(mut self) -> (TcpReader, TcpWriter) from self
fn read(mut self, mut buf: [u8]) -> int ! IoError
fn close(mut self) -> void ! IoError

# UdpSocket
fn bind(addr: SocketAddr) -> UdpSocket ! IoError
fn local_addr(self) -> SocketAddr ! IoError
fn send_to(self, data: [u8], addr: SocketAddr) -> int ! IoError
fn recv_from(mut self, mut buf: [u8]) -> (int, SocketAddr) ! IoError
fn close(mut self) -> void ! IoError
```

`parse` accepts numeric `ip:port` (IPv4) or `[ip]:port` (IPv6, with an
optional numeric scope ID) and returns `IoError.Argument` for invalid
input. Bind with port zero to request an OS-assigned port, then use
`local_addr` to retrieve it. `TcpListener.bind` also starts listening;
`accept` returns an independent connected stream and its peer address.
`TcpStream.read` fills only the returned prefix. Zero on a nonempty
buffer means EOF; an empty buffer performs no read. UDP sends and receives
one datagram per call. `recv_from` returns the number of bytes copied and
the sender's address; bytes beyond the buffer are discarded by the OS.
A zero count is not an EOF marker for UDP.

Use `var (input, output) = mut stream.split()` to read and write
concurrently. `TcpReader` implements `Read` with the same contract as
`TcpStream.read`. Lend one direction to a scoped task and use the other
on the caller. Each view is affine and `Send`, not `Share` or `Storable`.
Neither view can close the stream. Splitting borrows the socket without
allocating or duplicating its descriptor. Use the original stream again
after both loans end, including the drain of any tasks borrowing them.

`TcpStream` and `TcpWriter` implement `TextSink`, `Write`, `Output`, and `ProgressWrite`
with `IoError` as its writer error:

```vero
fn write_str(mut self, text: Str) -> void ! IoError
fn write_all(mut self, input: [u8]) -> void ! IoError
fn flush(mut self) -> void ! IoError
fn write_some(mut self, input: [u8]) -> (int, Result[void, IoError])
```

`write_all` retries the unwritten suffix. `write_some` reports the accepted
prefix and outcome of one offer. There is no Vero-side TCP write buffer:
`flush` checks that the stream is open but does not wait for peer receipt.
An accepted write means acceptance by the local OS, not by the peer.

Sockets are affine and `Send`, not `Share`. `close` invalidates the
handle on either outcome and succeeds on an already closed handle.
Dropping a live socket closes it best-effort without waiting. Ordinary
OS failures (including connection refusal) in `bind`, `connect`, or
`accept` give `IoError.Open` and return no new socket. Address queries and
receives default to `IoError.Read`, writes and flush default to `IoError.Write`,
and an OS close error reports `IoError.Close`. Existing sockets are not
implicitly closed on other failures.

`connect`, `accept`, receives, and sends or writes can suspend. Nonblocking
syscalls retry interrupts and park the current fiber on readiness when
necessary; a readiness race can park it again. The runtime deregisters
any cancelled wait before the call returns `IoError.Cancelled`. The
syscalls are the only operations that access the buffers, and checked
loans protect them for the whole call. A completed operation keeps its
ordinary outcome. Cancellation does not undo accepted bytes;
`write_some` and `write_all_progress` preserve the accepted prefix as
specified under [exact write progress](io.md#exact-write-progress).

## `std.env`

Hosted targets provide read-only access to process arguments, the
process environment, and directory discovery. Freestanding targets
omit `std.env`.

```vero
fn args() -> Args
```

`Args` is `Copy`, `Send`, and `Share`. It reads the host's immutable
program-long `argv` storage, so returned `Str` and `view [u8]` views carry
static storage and need no loan on `Args`. In a C-hosted native library
without a Vero executable entry point, `args()` is empty and no program
name is available. The library does not change the host's `SIGPIPE`
disposition.

```vero
fn len(self) -> int
fn is_empty(self) -> bool
fn get(self, index: int) -> Option[Str] ! Utf8Error
fn get_bytes(self, index: int) -> Option[view [u8]]
fn program(self) -> Option[Str] ! Utf8Error
fn program_bytes(self) -> Option[view [u8]]
fn bytes(self) -> opaque Cursor[view [u8]]
```

`len` counts user arguments excluding `argv[0]`. `get` and `get_bytes`
index user arguments (`0 <= index < len()`); out-of-range indices return
`Ok(None)` and `None`, respectively, without trapping. `get` validates the
selected argument as UTF-8 in O(arg length) without copying and returns
`Err(Utf8Error)` on invalid UTF-8. `program` and `program_bytes` inspect
`argv[0]` when supplied by the host. Use `get(i)?` to validate one user
argument at a time, or `get_bytes(i)` for raw bytes. All `Args` operations are
non-suspending and allocate nothing.

```vero
fn get_var(name: Str) -> Option[Text] ! IoError
fn current_dir() -> Text ! IoError
fn temp_dir() -> Text ! IoError
```

`get_var` returns an owned UTF-8 copy of the environment value, including
an empty value. Only an unset name yields `None`. An empty name or one
containing `=` or NUL reports `IoError.InvalidInput`; a non-UTF-8 value
reports `IoError.InvalidUtf8`. All three queries report `IoError.Allocation`
if the result buffer is refused.

`current_dir` returns an owned path or reports `IoError.Read` for an OS failure and
`IoError.InvalidUtf8` for a non-UTF-8 path. `temp_dir` returns the host's
configured temporary directory, falling back to `/tmp` if the path is
empty or not UTF-8. `temp_dir` neither creates the directory nor checks its
permissions. These operations allocate for owned results.

## `std.process`

`report(problem, context: path)` requires a `Diagnostic` problem.
It marks the command unsuccessful and
attempts one [bounded diagnostic](../spec/07-numerics-and-text.md#command-diagnostics)
on stderr. The optional `Str` context is appended after `: ` when nonempty.
Unlike text in the problem, context is printed verbatim. Both arguments
are borrowed only for this call. Execution continues even if stderr fails.

```vero
import std.process.report

fn main() {
    for input in ["10", "bad", "20"] {
        let n = int.parse(input) catch problem => {
            report(problem, context: "reading a count")
            continue
        }
        print(n)?
    }
}
```

This prints both valid numbers and exits with status 1. An explicit
nonzero exit status is preserved.

```vero
# Command methods
fn new(program: Str, args: [Str]) -> Command ! IoError
fn add_arg(mut self, arg: Str) -> void ! IoError
fn set_env(mut self, key: Str, value: Str) -> void ! IoError
fn set_working_dir(mut self, dir: Str) -> void ! IoError
fn set_stdin(mut self, input: [u8]) -> void ! IoError
fn run(self, timeout_ms: int = 30000) -> i32 ! IoError
fn capture(self, max_bytes: int = 67108864, timeout_ms: int = 30000) -> ProcessOutput ! IoError
fn stream(self, visit: (OutputChannel, view [u8]) -> Result[Control, IoError], timeout_ms: int = 30000) -> Option[i32] ! IoError

pub enum OutputChannel { Stdout, Stderr }
pub struct ProcessOutput { pub status: i32, pub stdout: Bytes, pub stderr: Bytes }
fn success(self) -> bool

fn exit(code: i32) -> never
```

`Command.new("/usr/bin/printf", ["%s", "a b"])?` copies the program
and two arguments without splitting words or invoking a shell. Pass
`[]` for no arguments. `add_arg` appends one more. `set_env` overrides one
inherited variable and `set_working_dir` sets the child's working directory. Neither
changes the parent. For a program without a slash, lookup uses `PATH`.
`set_stdin` copies arbitrary bytes for replay on each run. The last
successful setting wins, per key for `set_env`.

Construction and setters validate and copy their inputs before returning.
An empty or NUL-containing program or working directory reports
`IoError.InvalidPath`. An invalid environment name reports `IoError.InvalidInput`,
as in `get_var`. A NUL in an argument or environment value reports `IoError.Argument`.
Configuration storage refusal reports `IoError.Allocation`. A failed setter
leaves the previous configuration ready to run. `stream` reserves its
buffer before spawning and reports `IoError.Allocation` on refusal.
The host process library copies configuration again at launch; its
internal allocations are outside this refusal guarantee.

Each call to `run`, `capture` or `stream` starts a new process, borrowing
the configuration for reading. To get both output and status from one
run, call `let result = cmd.capture()?` and read `result.stdout`,
`result.stderr` and `result.status`. A stream visitor cannot change
the command while it is in use.

`run` inherits stdout and stderr and returns the exit status. By default
`run` also inherits stdin; `capture` and `stream` use the null device.
With configured input all three write to a pipe and close it after the last
byte, immediately for empty input. Input writes share the deadline and are
polled alongside captured output so a full pipe cannot prevent draining
another. Early pipe closure can return `BrokenPipe`.

A hosted task submits `run` or `capture` as one [blocking operation](io.md#blocking-io).
Scope cancellation can prevent launch but cannot interrupt that operation
once claimed. Use the command timeout to bound the child wait. For
`stream`, launch, each request for more output and the final wait are
separate operations. The visitor runs outside the blocking pool. If scope
cancellation prevents the next operation, `stream` reports
`IoError.Cancelled` after cleanup. Earlier visits still count.

`capture` collects arbitrary bytes into two owned buffers. `max_bytes` limits
their combined length: exactly the limit is allowed; one more byte returns
`IoError.TooLarge`. A zero byte limit allows only empty output. Dropping
`ProcessOutput` releases the buffers it still owns. `success` tests for
status zero.

`stream` calls `visit` serially with a channel and a nonempty chunk of at
most 8192 bytes. It preserves byte order within each channel, but neither
chunk boundaries nor the order between channels are specified. A chunk can
contain arbitrary bytes, including NUL or invalid UTF-8. The span borrows a
single reusable buffer without copying, only for that visit. The operation
uses bounded memory regardless of total output; any memory used by the
visitor is separate. Use `std.collections.Control`: `.More` continues the
drain, and `.Stop` ends it. A nonfallible visitor can be used with an adapter
such as `|channel, chunk| Ok(visit(channel, chunk))`. Use `stream` to inspect
or filter bytes as they arrive; direct file redirection alone does not let
the caller inspect each chunk.

All three operations use one monotonic deadline starting before spawn and
covering pipe I/O and the direct child's exit. `stream` checks that same
deadline before offering another visit. A visitor that stops or fails is
handled before checking the deadline again. Negative limits or timeouts return
`IoError.Argument` before spawning; a zero timeout returns `IoError.Timeout`
without spawning a valid command. A descendant keeping a pipe open can
cause a timeout even after the direct child exits. A visitor, OS spawn, or
cleanup may delay the return past the deadline.

After both EOFs and reaping the direct child, `stream` returns `Some(status)`.
On `.Stop`, a visitor error, an I/O error, or timeout, the runtime closes
the configured pipes, kills the direct child if still running, and reaps it. If reaping
cannot be established, the result is `IoError.Close`; otherwise `.Stop`
returns `None` and errors propagate unchanged. The runtime neither waits
for nor kills a process group. Failure returns no partial capture and does
not undo chunks already delivered or any other completed effects.

A nonzero child status is not an I/O error. The status is the exit code, or
`128 + signal` after termination by a signal. Spawn errors report
`IoError.Open`; unclassified input
write failures return `IoError.Write`, and other pipe or wait failures
default to `IoError.Read`. A valid builder remains
reusable after completion, stop, or failure. Dropping it releases its
configuration.
`exit` terminates the entire process with the given status, without
running Vero lexical cleanup or defers. On POSIX, the process's parent
observes only the low eight bits of the status.
