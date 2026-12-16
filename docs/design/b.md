# B · Immutable values

[Same three jobs](README.md). What if returning a value never asks the
caller to preserve another binding? Make lifetime management part of the
value representation instead.

Bindings are immutable. Records and text have snapshot semantics. Persistent
values can share immutable backing with automatic lifetime management.
`Value` means safe to retain this way, not necessarily cheap to retain.
Unique external resources live in library-managed scopes and cannot be
fields of `Value` records. A closure captures values; it cannot carry a
scoped resource out. Functions return their last expression. Local error
sets are inferred and compose by union. Public signatures declare effects.
`main` forwards its inferred failures to the launcher. There is no implicit
retry. Fallible calls need no propagation marker.

## CLI

```text
import std.io

fn main() =
    let best = io.stdin.lines(maxBytes: 65536)
        .filter(line => line.startsWith("WARN "))
        .fold(None, (old, line) => match old {
            None => Some(line)
            Some(previous) if line.byteCount > previous.byteCount => Some(line)
            _ => old
        })
    match best {
        Some(line) => io.writeLine(line)
        None => ()
    }
```

`lines` is a single-pass producer. `filter` and `fold` do not collect the
stream. Each delivered `Text` must remain stable if retained. Require bounded
backing per line, not a substring that pins every preceding chunk. A decoder
that overwrites its scratch must freeze or copy output before lending it to
this value interface. Even ignored lines may cost an allocation. Lazy
iteration alone does not establish bounded memory or allocation-free reads.

## Library

```text
// select
pub fn better[T: Value](a: T, b: T, before: (T, T) -> Bool) -> T =
    if before(b, a) then b else a
```

```text
// main
import select.better
import std.io

record Queue(name: Text, depth: Int)

fn main() =
    let a = Queue("east", 4)
    let b = Queue("west", 4)
    let selected = better(a, b, (x, y) => x.depth < y.depth)
    io.writeLine(selected.name)
```

Rebind `a` in a nested scope before printing. `selected` still names the
original snapshot, even if the new binding has a different type. This is
an easy promise for users and a real constraint on implementations. A queue
with a unique socket fails the `Value` bound. Selecting immutable queue
metadata instead works only if it is the metadata the caller needs. A live
socket operation needs a separate scoped selection API. Silently sharing the
socket would change the ownership contract.

## Service

```text
import std.http

pub fn echo(request: http.Request) -> http.Response =
    http.ok(request.path)

fn main() =
    http.listen("127.0.0.1:8080")
        .oneRequest(maxHeadBytes: 8192)
        .serve(echo, concurrent: 2, within: 5.seconds, for: 30.seconds)
```

`listen` describes an endpoint. `serve` acquires the resource and scopes
the child work. The server suspends acceptance **before** taking a third
socket. Shutdown interrupts that suspension. If admission fails, the server
closes the connection and releases capacity before propagating the failure.
All other [service rules](README.md#3-service-echo-one-path-per-connection)
apply. The response can share immutable header storage. If the parser reuses
mutable scratch, it must first materialize a stable path. A one-byte response
can otherwise keep an entire 8 KiB head alive through a slow write.

**Pressure point:** adding a fallible decoder changes the inferred error set
all the way to the next explicit boundary. Ask readers to locate the new
failure and identify the allocation sites without looking at private code.
A design that makes both difficult must improve its interfaces or narrow
its promise of transparency. A fixed-memory environment cannot simply assume
that persistence and fallible allocation are free.
