# Scale a column of velocities

Take the gain operation from the [physics table](../specimens/physics-table/README.md).
Multiply each velocity by a factor. No change in length or order. A column
may be empty, unaligned to a vector boundary or one element longer than a
work group. This is a paper design. The [measurements](../comparisons.md#what-did-explicit-vectorization-buy)
are from C++ and Metal, not Vero.

## 1. Keep the original

```text
import std.io.write_line

fn main() {
    let speeds = [2.0, 4.0, 6.0]
    let faster = speeds.map(|v| v * 1.5)?
    if faster.last() == Some(9.0) {
        write_line("Scaled")?
    }
}
```

The result contains `3.0, 6.0, 9.0`. Assume `F32` decimal literals in these examples. `speeds` is unchanged. `map` here is
an eager sequence operation, not a lazy recipe. The `?` pays attention to
allocation failure. Spelling this `speeds * 1.5` would leave an important
question open: does the expression allocate, update the input or defer the
work? Keep multiplication scalar until there is a clear answer for longer
expressions too.

## 2. Reuse an algorithm

Here is the public contract behind that call and a library function using
it. Neither needs a numeric type hierarchy or a second implementation for
closures.

```text
fn map[T, U](self: [T], apply: fn(T) -> U) -> Result[List[U], StorageError]
```

```text
// motion
pub fn scaled(speeds: [F32], factor: F32) -> Result[List[F32], StorageError] {
    speeds.map(|v| v * factor)
}
```

Read the extent once. Reserve space for the whole output before calling
`apply`. On refusal call it zero times. Otherwise initialize each final
slot once, in order. No initial zero fill, repeated growth or per-element
allocation by `map`. The callback may have costs of its own. A compiler
may combine independent iterations only when the observable behavior is
unchanged. The borrowed callback cannot escape into the output. `last()`
in the sample reads the final scalar by value, or returns `None`.

## 3. Reuse storage instead

```text
// motion
pub fn scale(mut speeds: [F32], factor: F32) {
    for v in mut speeds {
        v *= factor
    }
}
```

The caller writes `scale(mut speeds, 1.5)`. This is the [booking loop](trips.md)
on numbers. No new output, allocation failure or alignment obligation.
A caller with a live read of the same region cannot make this call. A
separate position column may still be read. A table must not grow while
an active column loan could be invalidated.

When the source must survive but the output can reuse storage, see
[frame allocation and layout](storage.md). In-place mutation is not the
only way to avoid fresh allocation.

## 4. Choose the lanes

A tempting interface would return the unprocessed tail from `packs4`.
That would require returning an exclusive loan just to finish a loop.
Instead, lend both the packs and the remainder during the call:

```text
import motion.scale
import std.simd.packs4

fn scale4(mut speeds: [F32], factor: F32) {
    packs4(mut speeds, |lanes| { lanes *= factor }, |rest| scale(mut rest, factor))
}
```

The first callback has type `fn(mut F32x4) -> Unit`. The second takes
`mut [F32]` once, including an empty remainder. No overlapping lanes, no
read past the end, no vector alignment precondition. Multiplication by a
scalar applies independently to each lane. With five elements the first
four go through the pack and the last through `scale`. This is an option
for a measured need, not the recommended spelling of this operation.

## 5. Use more CPU workers

```text
import motion.scale
import std.task.parallel_chunks

fn scale_parallel(mut speeds: [F32], factor: F32) {
    parallel_chunks(mut speeds, run: |part| scale(mut part, factor))
}
```

Let the library partition the column. If measurements justify controlling
the chunk size, use `parallel_chunks(mut speeds, size: 16384, run: |part| scale(mut part, factor))`.
That sets the number of elements per chunk except for a shorter final
chunk. It does not select the worker count.

`run` is a `shared fn(mut [F32]) -> Unit`. The environment shares the
factor. Each call gets exclusive access to a different part, not the whole
column. Capturing `speeds` again in the body conflicts with the partition.
The operation covers every element exactly once and joins before return.
If a worker refuses a chunk before taking it, the caller runs that chunk.
It must not repeat one already accepted. This policy suits independent,
infallible work. It promises neither a particular worker count nor speedup.

### When refusal matters: charge and record an attempt

A ledger charges up to a policy limit. Another worker records an
**attempt**, not a successful debit. Neither operation needs the other's
result. If the audit must certify the actual charge, run it after the
charge instead. Two integer updates alone wouldn't justify scheduling
tasks. They make the boundaries of larger jobs easy to check.

The [third safety gate](../design-witnesses.md#gate-3-regional-access-through-task-drain)
asks when the caller can use the ledger again. Start with a joined
operation over two disjoint fields, not a general task registrar.

```text
import std.task.{try_pair, SpawnError}
import work.{charge, record}

pub struct Ledger { balance: Int, limit: Int, events: Int }

pub fn process(mut ledger: Ledger) -> Result[Unit, SpawnError] {
    try_pair(mut ledger.balance, mut ledger.events,
        |balance, stop| charge(mut balance, ledger.limit, stop),
        |events, stop| record(mut events, stop))
}
```

The ledger module can name its own fields. The first closure reads
`ledger.limit`, not the whole ledger. The two exclusive inputs arrive
as arguments rather than mutable captures. Both workers may read the
limit. A helper taking the entire ledger, even for a read, would overlap
these writes. Pass just the limit or let the ledger module perform the
split. No caller needs to declare a named region.

```text
fn try_pair[A: Send, B: Send](mut left: A, mut right: B,
    first: shared fn(mut A, Stop) -> Unit,
    second: shared fn(mut B, Stop) -> Unit) -> Result[Unit, SpawnError]
```

This is a proposed library boundary for **explicit admission**, not
the default for parallel loops. Unlike `parallel_chunks`, it cannot run
a refused operation inline. The library attempts the left job first.
If refused, neither runs. If accepted, it attempts the right job. Each
accepted job runs once. On a second refusal it requests cancellation,
waits for the left job to finish, then returns an error distinguishing
which admission failed. `Stop` is a read-only signal, not a registrar.
A worker may already have completed or may finish despite cancellation.
Neither error promises rollback. Don't retry the pair blindly.

| Starting at balance 6, limit 10, events 0 | Balance after return | Events |
| --- | --- | --- |
| Both admitted | 7 | 1 |
| First refused | 6 | 0 |
| Second refused, first stops before writing | 6 | 0 |
| Second refused, first finishes the charge | 7 | 0 |

### What must survive until return

`Send` here is a **checked safety promise** that a worker can take
exclusive responsibility for a value, including any reachable state
and cleanup obligations. It doesn't permit simultaneous readers.
[Share](candidate.md#which-calls-may-overlap) permits those readers but
doesn't by itself authorize an exclusive handoff. A thread-affine guard
is the counterexample. Neither property extends a loan. Check built-in
types and public promises at the provider, not by inspecting private
fields at each call. Ordinary user-defined traits cannot assert these
properties without the safety check.

After second refusal, request cancellation before leaving the admission
scope. Its local cleanup must not touch borrowed worker state. The
library must wait for **all** accepted work and its cleanup before
returning, even if it discarded an internal handle. Only then can the
caller handle the error, run outer cleanup that reads the ledger, or
use the ledger again. Don't promise an order between independent worker
cleanup and admission-local cleanup. A cancellation request isn't a
deadline on return.

| Cross-module edit | Required response |
| --- | --- |
| Replace the event job with a writer of `ledger.limit` | Reject the overlap with the first closure's read, including through a helper. |
| Change the first call to inspect the entire ledger | Reject the whole-record read during exclusive field access. |
| Have a worker borrow a local destroyed before drain | Reject at capture, even if the worker usually finishes early. |
| Forward a scoped callback to a registrar that can outlive this call | Reject. Forwarding to a joined operation that finishes here is different. |
| Use the ledger after a failed `try_pair` | Accept. The operation returned only after drain. Inspect the surviving state. |

The [separate-module control](../comparisons.md#when-can-the-parent-reuse-a-ledger)
uses real threads and scripted admission. It checks these traces, not
scheduler performance. The working design keeps the join boundary.
Defer general registrars, descendant admission, detached work, transferable
task handles and handle-delivered views. The pair borrows its arguments;
it doesn't promise recovery of a moved request. [Refusal with owner
return](spool.md) needs an explicit outcome. This example doesn't
establish a general named-region or task API.

## 6. Put the work on a GPU

```text
import std.compute.{Device, DeviceError, wait, download}

fn amplify(mut sample: F32, factor: F32) {
    sample *= factor
}

pub fn scale_gpu(device: Device, mut speeds: [F32], factor: F32)
    -> Result[Unit, DeviceError] {
    let data = device.upload(speeds)?
    let job = device.submit(take data, amplify, factor)?
    let done = wait(take job)?
    download(mut speeds, take done)
}
```

The caller chooses the device, not a workgroup width. These samples
are independent. Let the backend choose a legal width. To request a
specific launch use `device.submit(take data, amplify, factor, group: 256)?`.
Reject an unsupported request before dispatch rather than silently
changing it. Neither form authorizes a CPU fallback.

`submit` specializes a one-dimensional
kernel from the named function. Give each active invocation one exclusive
sample and a copied scalar. A padded invocation must never form an invalid
reference. Empty input needs no dispatch. Device code must be checked for
target support before launch. A host-only call such as `write_line` in
`amplify` must fail at the device use, not silently switch to a CPU loop.
This interface does not cover the barriers and shared tiles needed by
[transpose](../specimens/gpu-transpose/README.md).

`upload` finishes reading host bytes before returning a device owner.
Submission transfers it to the job. A refused submission disposes of the
unsubmitted buffer; an accepted job keeps storage live until device access
has ended, even on failure or abandonment. `wait` consumes the job and
returns the owner only on successful completion. Dropping the job cannot
make its storage reusable early. `download` consumes the completed buffer,
stages the result and publishes it to the host only on success. On failure
the caller's column is unchanged. No implicit transfer at a field read.

For a workload that exchanges values between lanes, see [matrix
transpose](transpose.md). An edge lane without a source value can still
be responsible for a valid destination.

## Change the workload before changing the default

Run a second transform before reading back. Pass `done` to the next
submission instead of downloading and uploading again. A failed second
submission still leaves the host input unchanged. Trying to reuse `data`
while the first job runs must fail at the use after transfer. The extra
control now removes a whole round trip. It does not prove a GPU wins.

Keep the eager operation and the ordinary mutable loop as the starting
points. For this workload the reference evidence favors improving the
output builder over teaching everyone SIMD. Parallel and GPU scheduling,
failure paths, irregular layouts, floating-point edge cases and direct
kernel access still need separate qualification before adoption.
