# Parallel and Heterogeneous Compute Specimen

**Design-only specimen** exercising [Chapter 8: Concurrency and Unified CPU/GPU/TPU Compute](../../spec/08-concurrency-and-compute.md). Not yet supported by the current compiler.

## Covered contracts

1. **Structured CPU concurrency (`scope` / `spawn`):** `bump_halves` splits a mutable slice into disjoint halves and spawns two `Send` closures borrowing caller stack storage directly. Both tasks are guaranteed to drain before `scope` exits, including when the second spawn returns an error.
2. **Disjoint `region` concurrency:** `Counters` declares pairwise-disjoint `pub region`s so two tasks in a `scope` can mutate `left` and `right` concurrently without a lock or wrapper split.
3. **Portable bulk compute (`portable fn` + `compute.map_reduce`):** `square_scaled` and `energy` run the exact same checked Vero code on `.Cpu` or `.Gpu(g)` with deterministic wrapping arithmetic and explicit scalar capture.
4. **Explicit GPU tile kernel (`kernel[gpu.workgroup]`):** `transpose_tile` stages into padded workgroup scratch and cannot read the staged tile before a uniform barrier. `transpose_device` distinguishes pre-admission refusal, which returns owned buffers, from failures after admission, which cannot return them for reuse.

## A rectangular transpose, not six independent square transposes

Read the [device-resident caller](main.vro) with the [tile contract](../../spec/08-concurrency-and-compute.md#level-2-explicit-gpu-kernels-and-safe-async-submission).
For a row-major `32×48` input filled with its own linear offsets, the result is
`48×32`. Each input `(r, c)` at offset `r * 48 + c` reaches `(c, r)` at offset
`c * 32 + r`. For example, input `(17, 34)` is `850`, which must appear at
output `(34, 17)`, offset `1105`. The grid maps `2×3` source tiles to `3×2`
destination tiles by swapping tile coordinates. The kernel only swaps coordinates
*inside* its tile. Disjoint writes alone do not establish the global mapping.

## Who owns the buffers?

The [owned completion contract](../../spec/08-concurrency-and-compute.md#owned-tile-submission-and-completion)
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
