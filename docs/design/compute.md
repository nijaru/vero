# Scale a column of velocities

Take the gain operation from the [physics table](../specimens/physics-table/README.md).
Multiply each velocity by a factor. No change in length or order. A column
may be empty, unaligned to a vector boundary or one element longer than a
work group. This is a paper design. The [measurements](../comparisons.md#what-did-explicit-vectorization-buy)
are from C++ and Metal, not Vero.

## 1. Keep the original

```text

fn main() {
    let speeds: Array[F32, 3] = [2.0, 4.0, 6.0]
    let faster = speeds.map(|v| v * 1.5)?
    if faster.last() == Some(9.0) {
        print("Scaled")?
    }
}
```

The result contains `3.0, 6.0, 9.0`. The array supplies the element
type. The multiplication and comparison therefore check their literals
as `F32` too. Without the annotation the same program uses `F64`.
`speeds` is unchanged. `map` here is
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
import std.list.List
import std.memory.StorageError

pub fn gain(v: F32, factor: F32) -> F32 {
    v * factor
}

pub fn scaled(speeds: [F32], factor: F32) -> Result[List[F32], StorageError] {
    speeds.map(|v| gain(v, factor))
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
fn amplify(mut sample: F32, factor: F32) {
    sample = gain(sample, factor)
}

pub fn scale(mut speeds: [F32], factor: F32) {
    for v in mut speeds {
        amplify(mut v, factor)
    }
}
```

The caller writes `scale(mut speeds, 1.5)`. The one-line loop in a
standalone program can simply use `v *= factor`. Here the library
shares `gain` with the allocating version and `amplify` with the device
version below. Export `gain` because [the display](live-frame.md) projects
the same value from a record. Keep `amplify` private. This is the [booking loop](trips.md)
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

### Change the calculation once

Now damp negative velocities. Insert this line before the multiplication
in `motion.gain`: `if v < 0.0 { return v * factor * 0.5 }`. Test with
a factor of 1.5:

| Five inputs | −4 | 2 | 0 | 4 | −4 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Required | −3 | 3 | 0 | 6 | −3 |
| Old pack, updated tail | −6 | 3 | 0 | 6 | −3 |

The same input gets two answers in one call. The four-lane multiply
duplicated the formula. It still type-checks. A Rust control reproduced
both rows at opt 0 and 3 by grouping four scalars and a tail. It also
checked independent and pooled outputs, a busy slot and reuse after
release. This tests the partition, not SIMD code generation.

**Keep the scalar loop as the default.** A compiler can vectorize it
when equivalent. Don't ship `scale4` as another public implementation
of this algorithm. Explicit lanes remain useful when the algorithm
itself exchanges lanes or requires a particular layout. Such a version
needs its own equivalence checks, including the tail.

The parallel and device paths below still call the scalar definition.
That is a source-level prediction. Device support for the branch and
agreement on floating-point behavior still need target checks.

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
The pair borrows its arguments. It doesn't support a changing number
of jobs or promise recovery of a moved request. For [work discovered
during a run](tasks.md), keep the join but pass owned jobs to a shared
worker. A job's refusal can then return that specific owner.

## 6. Put the work on a GPU

```text
// motion
import std.compute.{Device, DeviceError, download}

pub fn scale_gpu(device: Device, mut speeds: [F32], factor: F32)
    -> Result[Unit, DeviceError] {
    var data = device.upload(speeds)?
    device.run(mut data, amplify, factor)?
    download(mut speeds, take data)
}
```

The caller chooses the device, not a workgroup width. These samples
are independent. Let the backend choose a legal width. To request a
specific launch use `device.run(mut data, amplify, factor, group: 256)?`.
Reject an unsupported request before dispatch rather than silently
changing it. Neither form authorizes a CPU fallback.

`run` specializes a one-dimensional
kernel from the named function. Give each active invocation one exclusive
sample and a copied scalar. A padded invocation must never form an invalid
reference. Empty input needs no dispatch. Device code must be checked for
target support before launch, including the call from `amplify` to
`gain`. A host-only call such as `print` in either must fail at the device use, not silently switch to a CPU loop.
This interface does not cover the barriers and shared tiles needed by
[transpose](../specimens/gpu-transpose/README.md).

`upload` finishes reading host bytes before returning a device owner.
The ordinary operation borrows that owner exclusively. `run` returns
only after device access ends, even on error. Refusal leaves the device
buffer unchanged. Execution failure can leave partial writes. The `?`
then exits without downloading. `download` stages the result and publishes
to the host only on success. This command therefore preserves the original
host column on any failure. A caller working directly on device storage
doesn't get that rollback.

Run a second transform before reading back by adding another
`device.run(mut data, amplify, factor)?`. No second upload, no intermediate
download and no task handle. There is still a host wait between operations.
The [transpose](transpose.md) uses the same joined boundary for disjoint
source and destination matrices.

## When the host has other work

Only introduce a job if the caller can use the time between submission
and completion. For the same kernel, the asynchronous entry point in
the same module is:

```text
import std.compute.{Device, Buffer, Job, Refused}

pub fn start(device: Device, take data: Buffer[F32], factor: F32)
    -> Result[Job[F32], Refused[F32]] {
    device.submit(take data, amplify, factor)
}
```

`Refused[T]` owns the **original** `Buffer[T]` and the reason. It is
available only if no work in this submission was admitted. The original
binding is moved on both paths. Recover the owner from the refusal, not
by using the old binding. On acceptance, `wait(take job)` consumes the
job and returns the owner on success. On execution failure this version
disposes of the storage after device access ends. It never presents an
incomplete result as a successful buffer. Use the borrowing call above
when the caller must retain the initialized device allocation.

### Who can recycle the buffer?

A job is a way to observe completion. The runtime separately owes safe
retirement of every accepted use. It must establish that protection
**before** a device can start. The last user to finish releases the last
device claim, not necessarily the last user to submit.

| Event | What the host can do |
| --- | --- |
| Admission refused | Immediately recover the unchanged owner. |
| Cancellation requested, observer timed out or job dropped | Stop observing. No permission to read, mutate, free or recycle pending storage. |
| First pass finished, dependent copy pending | Keep the source protected through the copy's last read. Protect the destination through its last write. |
| A second pass was refused after a first was accepted | Wait for the first. Its writes stand. The pair was not refused unchanged. |
| All accepted uses ended | Return a successful owner to its observer, or retire abandoned storage once. A live owner still prevents pool reuse. |

Quiescence means **no more device accesses**, not successful output.
If a backend loses contact with the device, an error alone isn't proof.
Keep the storage unavailable until the backend can establish that access
has ended. Don't promise a bounded wait. A pool or device shutdown must
still drain outstanding uses even if nobody keeps a ticket. There is no
implicit host mapping, timeout API or dependent-pass syntax in this sketch.

The [gated Metal control](../comparisons.md#when-can-a-device-buffer-be-recycled)
holds the second command back while the first completes. It tests the
runtime obligation, not a general device fault recovery guarantee.

## What fixed tree fixes

A left fold combines the seed with each item in sequence. `.FixedTree`
pairs adjacent logical elements from the left, carries an odd last element
unchanged to the next level and repeats until one remains. Combine the
seed on the left exactly once at the end. Empty input returns the seed.
Worker count, vector width and device group size cannot change these
pairs. A target unable to honor the requested operation must reject it,
not substitute a fast reduction.

With round-to-nearest, ties-to-even binary32, seed zero and inputs
`[16777216, 1, 1, -16777216]`, a left fold gives **0** and the fixed
tree gives **1**. This distinguishes adjacent pairing from a sequential
tail even on one worker. For five inputs the tree is
`(((a + b) + (c + d)) + e)` before the seed. Padding with another seed
changes the operation.

The tree fixes grouping, not the behavior of arbitrary user code or
NaN payloads. Require the specified scalar operations at every node;
no implicit reassociation, contraction or change of precision. A
modular integer sum can explicitly allow regrouping because the
result is invariant. Timing and temporary storage remain target
properties.

### Can an imported helper promise the same total?

The [physics table](../specimens/physics-table/main.vro) checks energy
for two particles. That sum cannot distinguish two trees. In a temporary
edit, sum signed velocities for unit masses instead. Move the reduction
from the caller into this module without moving tensor ownership out of
the operation:

```text
import std.compute

portable fn identity(v: f32) -> f32 { v }
portable fn add(a: f32, b: f32) -> f32 { a + b }

pub fn momentum(target: compute.Target, values: Span[f32]) -> f32 ! compute.Error {
    let input = compute.Tensor.from_span(values)?
    compute.map_reduce(target, input, identity, add, seed: 0.0, policy: .FixedTree)?
}
```

On the four velocities above, both versions returned **1**; the ordinary
loop returned **0**. A caller branching on positive momentum would take
different paths. This is about matching a chosen evaluation order, not
accuracy: the exact sum is **2**. A caller reproducing a sequential log
should keep the loop.

The signature exposes the borrowed input and possible failure, not the
choice of tree. If reproducibility is part of this helper's API, document
the policy there. The [current library](../stdlib.md) promises independence
from worker count but doesn't name the pairs. The smallest proposed
change is to define the pairs and seed position above for the existing
policy. No new overload, type parameter or default is needed.

To check grouping without floating-point effects, use inputs 1 through
`n`, an identity map and `pair(a, b) = 31 * a - b` modulo 2³². Generate
expectations independently by repeatedly replacing adjacent pairs,
carrying an odd tail and finally pairing 17 with the root. For lengths
0, 1, 2 and 7 the expected results are 17, 526, 498 and 4294947325.
Seven leaves distinguish combining the last two subtrees first from
folding the three remaining subtrees left to right. See the
[qualification record](../qualification.md#reduction-order-checks) for tested
placements. These observations are not a portable guarantee.

## Change the workload before changing the default

Keep the eager operation and the ordinary mutable loop as the starting
points. For this workload the reference evidence favors improving the
output builder over teaching everyone SIMD. Parallel and GPU scheduling,
failure paths, irregular layouts, floating-point edge cases and direct
kernel access still need separate qualification before adoption.
