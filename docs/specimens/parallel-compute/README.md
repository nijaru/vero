# Parallel and Heterogeneous Compute Specimen

**Design-only specimen** exercising [Chapter 8: Concurrency and Unified CPU/GPU/TPU Compute](../../spec/08-concurrency-and-compute.md). Not yet supported by the current compiler.

## Covered contracts

1. **Structured CPU concurrency (`scope` / `spawn`):** `bump_halves` splits a mutable slice into disjoint halves and spawns two `Send` closures borrowing caller stack storage directly. Both tasks are guaranteed to drain before `scope` exits, including when the second spawn returns an error.
2. **Disjoint `region` concurrency:** `Counters` declares pairwise-disjoint `pub region`s so two tasks in a `scope` can mutate `left` and `right` concurrently without a lock or wrapper split.
3. **Portable bulk compute:** `energy` uses modular addition, [`calibration.vro`](calibration.vro) fixes the floating-point addition tree, and [`tone.vro`](tone.vro) transforms an image into an ordered host list. CPU and accelerators use the same source for a supported operation.
4. **Explicit GPU tile kernel (`kernel[gpu.workgroup]`):** `transpose_tile` stages into padded workgroup scratch and cannot read the staged tile before a uniform barrier. `transpose_device` distinguishes pre-admission refusal, which returns owned buffers, from failures after admission, which cannot return them for reuse.

## Tone adjustment on a CPU or GPU

The [caller](tone.vro) takes `.Cpu` or `.Gpu(g)`. The `tone_transform` factory
captures `Tone` by value and publishes `opaque (portable fn(u8) -> u8 + Transfer)`.
`map_to_host` can check both placement and environment transfer through that
signature. For a grayscale row-major raster with
samples `[0, 3, 10, 20, 121, 255]`, black level 10, gain 3, and ceiling 200,
the output is `[0, 0, 0, 30, 200, 200]`. Subtraction floors at 0 and multiplication
saturates at 255 before applying the ceiling. The result is consumed after the
input array's scope ends. This is the raster step, not another PGM parser.

`energy` in [main.vro](main.vro) uses a checked `comptime if` to select the
squared term. Its two-iteration `comptime for` keeps one initialized `u32`
accumulator and uses wrapping multiplication. The static branch and loop
are checked from their declared bounds before expansion.
[Bounded compile-time evaluation](../../spec/05-generics-and-traits.md#bounded-compile-time-evaluation)

| Case | Required outcome |
|---|---|
| CPU or supported GPU | Same length, element values and index order; input unchanged |
| Extract the lift and clip into helpers instead of spelling them inline | One logical map, same result, no intermediate host list |
| Capture a `ref Tone` with `[tone]` and call `adjust(pixel, tone.*)` | Reject at the bulk boundary even if the descriptor is `Copy`; use a by-value `Tone` snapshot |
| Empty, eligible input | Empty output; no element calls. No guarantee of enqueue or device health |
| Unsupported runtime target | Typed error, no CPU fallback, including on empty input |
| Allocation, transfer, execution or observation error | No returned list; the caller can use or drop the original input. Backend storage remains protected if work might still access it |

`map_to_host` is a [host-result boundary](../../stdlib.md#mapping-to-a-host-result),
not a free placement conversion. Two pointwise functions can call one another
inside one operation, but a histogram-based remap needs aggregate counts before
it can compute a new pixel. Two host-result calls would bring intermediate data
back to the host. Keep that as a separate resident-pipeline test rather than
pretending the pointwise example solves residency or scheduling.

## Inspect exposure with a histogram

[This design-only raster stage](histogram.vro) takes the same 8-bit samples as
[PGM inspect](../../../examples/pgm-inspect/README.md) with a maximum of 255.
The host still checks the file header, dimensions, and exact raster length.
The caller can inspect the original samples or a negative. The
[byte-frequency operation](../../stdlib.md#byte-histogram)
counts the original samples. The host reads bin `255 - i` to get the count
for inverted value `i`. This works on the 256 counts without a second image
or another device operation. The same host loop derives min, max, highlights,
and mode in both cases. It visits output bins in ascending order to choose
the lower bin on ties; this is report policy, not a GPU update order.

| Input or change | Required outcome |
|---|---|
| `[32, 10, 35, 121, 65, 66]` | Min 10, max 121, no highlights, mode 10 |
| Inspect the negative of those samples | Min 134, max 245, six highlights, mode 134; original bytes unchanged |
| `[255, 255, 0]` | Min 0, max 255, two highlights, mode 255 |
| Empty raster-stage input | Zero bins, no exposure report; this does not admit an empty PGM file |
| Target cannot count exactly or observation fails | Typed refusal, no partial exposure or quiet CPU rerun |

An ordinary host loop remains the simplest implementation for small inputs
and reusable stream chunks. A reduction over one-hot arrays or 256 independent
scalar reductions can express the same counts, but neither gives a direct
way to say “one sample, one bin.” The [Metal controls](../../../comparisons/probes/histogram/README.md)
compute the same bins with direct atomics and with private workgroup totals.
The operation leaves that choice to the backend. A fused bin selector could
also produce the same results, but this caller doesn't need to run one per
pixel. It doesn't need a general scatter API or automatic residency either.

## Reuse a palette across two renders

[The palette caller](palette.vro) replaces a tone formula with a runtime
table. It snapshots 256 entries, changes the original, and renders two
images after the original table's scope ends. The result for pixels
`[0, 1, 127, 255]` is `[255, 254, 128, 0]`; the second image
`[255, 0, 255]` gives `[0, 255, 0]`. The caller can choose the target
for each render; the lookup code stays the same.

`Palette.snapshot` copies the table, and each render captures its entries
by value again. Inside the portable callback, the extracted lookup borrows
that local table; the source does not copy a table per pixel. This says
nothing about physical staging or caching. Capturing the host table's
reference instead is invalid at the map boundary. A byte index widened
without loss is in range for 256 entries, including 255. Changing the
table to 255 entries requires checked lookup or a narrower proved index.

The named palette keeps its fields private. A separate factory could publish
the same `Transfer` bound as `tone_transform`. The
[Mojo and Swift/Metal controls](../../../comparisons/probes/palette/README.md)
exercise the table lookup and value behavior.

## Keep a calibration decision when changing targets

[The calibration caller](calibration.vro) scales signed residuals once and
reports both the total and whether it lies in `[-0.5, 0.5]`. The client uses
the same `calibrate` function after choosing a target, including when reading
a batch from the middle of a larger buffer. `.PairwiseSum` fixes the order of
addition from the batch's own index zero. The extracted `scale` helper still
runs inside the map; the caller does not ask for an intermediate host list.

| Case | Required outcome |
|---|---|
| `[2^26, 1, -2^26, 1, 0.25]` in `f32`, gain 1 | `0.25`, `.WithinLimit`; a serial fold gives `1.25` and changes the decision |
| Same batch, gain 2 or 4 | `0.5` is `.WithinLimit`; `1` is `.OutOfLimit` |
| Eligible empty batch vs. singleton `-0` | `+0` and `.Empty` vs. `-0` and `.WithinLimit` |
| NaN or infinite total | `.OutOfLimit`, not `.Empty` |
| Target cannot meet the strict policy | Placement diagnoses or the call returns a `ComputeError`; no calibration report or CPU fallback |

An explicit reduction tree gives a stable decision on supported targets, not
necessarily an accurate estimate of the mathematical sum. Separately summing
arbitrary chunks and adding their totals need not give the same answer. The
[reference probes](../../../comparisons/probes/reduction/README.md) compare three
trees and show why matching the tree is insufficient: the tested Metal path
flushes subnormals even with unsafe floating-point optimizations disabled.

## Two resident stencil passes

[The stencil caller](stencil.vro) applies the same wrapping three-value sum
to two successive generations of a row. A missing neighbor contributes zero
**at each pass**. Starting with `[1, 2, 4, 8]`, the first pass writes
`[3, 7, 14, 12]` and the second writes `[10, 24, 33, 26]`. An in-place
left-to-right loop instead gives `[3, 9, 21, 29]` on its first pass.
Each pass reads a complete old generation and writes distinct positions in
the other buffer.

`StencilQueue.submit_pair` is the specimen's library interface for a backend.
It validates two distinct initialized `u32` buffers of equal nonzero length
on the selected device. It acquires both owners, runs `image → scratch` and
then `scratch → image`, and returns the original owners as
`StencilPair { image, scratch }` on successful quiescent completion.
`image` then holds the second generation and `scratch` the first. A later
pair can reuse both allocations. The host convenience downloads only the
final image and drops scratch after the wait.

| Boundary | Required outcome |
|---|---|
| Validation or preparation refuses before any possible admission | `RefusedStencilPair` returns both original, unchanged buffers and the cause. |
| First pass might be admitted, second submission fails | Return a ticket that reports failure, not a synchronous refusal with buffers. Protect both allocations until access is ruled out. |
| First pass fails, but the device can still execute the second | Only allowed with the required ordering/exclusion and safety for any valid input words. These initialized buffers and the total wrapping sum provide that value-independent safety; the result is not published. |
| Last pass finishes, but earlier success is unknown | No successful result. Quiescence is not evidence of correct values. |
| Ticket is abandoned or observation fails | Neither buffer goes back to the caller; an in-flight access still needs protected storage. |

Waiting between resident passes would avoid the aggregate completion question
without a host round trip, but would wait twice and need a pass API that
returns both allocations. If the caller only needs final values, a single
out-of-place kernel can recompute neighboring first-pass results instead.
It must treat out-of-row *first-pass centers* as zero—an ordinary zero-padded
five-tap convolution gives the wrong value for a singleton. That alternative
trades some extra computation for avoiding the resident intermediate. This
specimen specifically tests keeping both generations, not how every stencil
should be scheduled.

[Current Vero CPU and Swift/Metal controls](../../../comparisons/probes/stencil/README.md)
exercise the numeric comparison. They do not qualify Vero device submission,
driver failure recovery, or the proposed library operation.

## A rectangular transpose, not six independent square transposes

Read the [device-resident caller](main.vro) with the [tile contract](../../stdlib.md#gpu-tiled-transpose).
For a row-major `32×48` input filled with its own linear offsets, the result is
`48×32`. Each input `(r, c)` at offset `r * 48 + c` reaches `(c, r)` at offset
`c * 32 + r`. For example, input `(17, 34)` is `850`, which must appear at
output `(34, 17)`, offset `1105`. The grid maps `2×3` source tiles to `3×2`
destination tiles by swapping tile coordinates. The kernel only swaps coordinates
*inside* its tile. Disjoint writes alone do not establish the global mapping.

## Who owns the buffers?

The [owned completion contract](../../stdlib.md#owned-submission-and-dependent-passes)
separates the following outcomes. These are design cases, not test results.

| Event | What the caller gets | What can happen to the buffers |
|---|---|---|
| Wrong size, layout, or device rejected before admission | `Refused` with the original `src`, `dst`, and cause | No work from this submission can access them. The caller can correct the mismatch and resubmit the same handles when the cause permits. |
| Enqueue may have succeeded despite an error | A ticket, not `Refused` | The queue holds both owners. Neither can be reclaimed until further access is ruled out. |
| Successful `wait` | A complete `dst` of shape `48×32` | After quiescence, `dst` may be downloaded and `src` reclaimed. |
| Execution failed; quiescence is known | A `Wait` error, no buffer | The queue can reclaim storage; quiescence does not make partial results valid. |
| Observation failed without proof of quiescence, or the ticket was dropped | A `Wait` error or no observation | Work may continue. Dropping the ticket neither blocks nor cancels; the queue keeps protection until completion or equivalent proof. |

Returning only `ComputeError` is reasonable for the host convenience because it
discards its local buffers on refusal rather than offering retry. The
`transpose_device` caller preserves them without reconstructing owners. A borrowed
variant would instead need a scope that drains even on `?`: there is no movable
owner to keep the caller's storage alive after exit. A destructor that always waits
would hide a blocking operation and still need a separate error boundary.

Returning allocations after a *quiescent failure* could be worthwhile for a
multi-stage pipeline, but it would need to distinguish reclaimable storage from
a valid result. This one-shot caller doesn't choose that API or a queue-chaining
policy. It also does not qualify fences, reset, quarantine, or physical GPU behavior.
