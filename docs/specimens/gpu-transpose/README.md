# GPU transpose

[main.vro](main.vro) uploads a three-by-five matrix, squares it on the
device, then dispatches [a tiled transpose](kernels/lib.vro). Readback
must produce five rows of three values, beginning with `[1, 36, 121]`
and ending with `[25, 100, 225]`. The host checks every cell.

Run `vero check` here to check the kernels without a device. `vero run`
requires a [GPU backend](../../qualification.md#implementation-and-qualification).
The program exits silently on success and propagates `gpu.Error` on
failure. It does not fall back to a CPU transpose.

## Gate 4: device completion

The readback job holds exclusive access to the host buffer until its
consuming `wait` establishes quiescence. The host can then read and
overwrite the buffer. Move this existing line immediately before
`(take downloaded).wait()?`.

```vero
host[0] = 0.0
```

The checker rejects the write because readback still holds the loan. Dropping the
handle or requesting cancellation cannot release that loan.

## Negative controls

Apply each change independently.

1. Submit `transpose` with `gpu.tiled[3, 3](groups)`. The checker rejects
   `Launch[3, 3]` for `gpu.Grid[2, 2]`. Changing the kernel to `gpu.Grid[3, 3]`
   as well exposes a second error: with the stride still two, neighboring
   workgroups would write overlapping cells.
2. Submit the unchanged transpose with `gpu.tiled[2, 2]((2, 2))` for
   the 15-element matrix. Its published `requires` predicate checks
   `grid.groups().0 * side >= width`, `grid.groups().1 * side >= height`
   and both span lengths. This version passes `vero check`, but admission
   fails at runtime: two groups cover only four of the five columns.
3. Add `and index != 0` to the destination store guard. This sparse
   variant remains legal with the original grid. The skipped cell
   retains its initialized zero, so checked readback yields zero and the
   host's first assertion fails (it expects `1.0`). Omitting a store
   cannot expose uninitialized data.
4. Insert `if lx == 0 { return }` before `block.tabulate(...)`
   or, independently, before `block.sync()`. Each change lets some lanes
   bypass a collective and rejects under workgroup uniformity checking.

## Cost and lowering

The square pass uses the lane-disjoint slices from `grid.partition`.
For the transpose, a three-by-two grid of workgroups uses
`gpu.Block[2, 2]` to stage two-by-two tiles. Its lane coordinates are
checked `Index[2]` values that widen losslessly to `int` in address
arithmetic. Out-of-bounds input cells produce zeros without a load.
Tabulation synchronizes publication. Every lane reads the tile and
reaches the explicit barrier before any lane tests its output bounds.
Each valid destination uniquely determines the group and lane by quotient
and remainder. Guarded stores discard the padded tail.

The launch uses device spans and bounded workgroup scratch. The host
arrays coerce to spans at upload, readback, and verification. The
readback's exclusive span still borrows the host array until `wait`.
The program uploads once and downloads once.
[Direct GPU kernels](../../spec/08-concurrency-and-compute.md#direct-gpu-kernels)
