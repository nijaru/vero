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
