# GPU transpose

[main.vro](main.vro) uploads a three-by-five matrix, squares it on the
device, then dispatches [a tiled transpose](kernels/lib.vro). Readback
must produce five rows of three values, beginning with `[1, 36, 121]`
and ending with `[25, 100, 225]`. The host checks every cell.

## Gate 4: device completion

The readback job holds exclusive access to the host buffer until its
consuming `wait` establishes quiescence. The host can then read and
overwrite the buffer. Move this existing line immediately before
`downloaded.wait()?`.

```vero
host[0] = 0.0
```

The write would race hardware with a still-protected loan. Dropping the
handle or requesting cancellation cannot release that loan.

## Negative controls

Apply each change independently.

1. Submit `transpose` with `gpu.tiled[3, 3](groups)`. With the
   unchanged two-cell stride, three-by-three workgroups would produce
   overlapping stores at nine valid destination cells. The typed
   admission interface rejects `Launch[3, 3]` for `gpu.Grid[2, 2]`
   before enqueueing.
2. Submit the unchanged transpose with `gpu.tiled[2, 2]((2, 2))` for
   the 15-element matrix. Its published `requires` predicate checks
   `groups.x * 2 >= width and groups.y * 2 >= height` and both span
   lengths before enqueueing. The width extent is four and admission
   refuses because the fifth column would be missed.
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
