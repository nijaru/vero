# Transpose a matrix without losing the edge

Square every cell of a row-major matrix and physically transpose the result.
For three rows of five values, 1 through 15, the result has five rows of
three. Its first row is `1, 36, 121` and its last is `25, 100, 225`.
This reuses the [existing specimen](../specimens/gpu-transpose/README.md)
as a test of a new interface. The snippets are proposals, not compiler input.

## Start with the result

```text
fn squared_transpose(src: Matrix[F32]) -> Result[Matrix[F32], StorageError] {
    src.transposed().map(|x| x * x)
}
```

`transposed()` returns a read view `from(self)`. It swaps the dimensions
and strides, not the elements. `map` reads in the view's logical order and
builds one dense result in that shape. No intermediate squared matrix.
The result outlives the source. Keeping the view instead would prevent
replacing the source while the view is in use. A strided traversal may be
expensive even though constructing the view is cheap.

## Keep the work on a device

A different caller already has two device matrices. It wants to reuse the
destination and square during the transpose. It does not need a host copy.

```text
import std.compute.{DeviceMatrix, DeviceError, transpose_into}

fn square(x: F32) -> F32 { x * x }

pub fn run(src: DeviceMatrix[F32], mut dst: DeviceMatrix[F32])
    -> Result[Unit, DeviceError] {
    transpose_into(src, mut dst, square)
}
```

Require disjoint, dense matrices on the same device with reversed shapes.
Check shape, size arithmetic and launch limits before writing. Empty input
needs no launch. The library may choose a direct or tiled implementation.
It must not run the transform on the host or allocate a second full matrix.
Only a device-callable, side-effect-free scalar transform is eligible here.
Reordering a general callback would change the [ordinary map contract](compute.md#2-reuse-an-algorithm).

This call waits for device access to end, including on failure. Admission
failure leaves `dst` unchanged. An execution failure can leave it partially
updated, so use an initialized destination and do not publish it as a
completed result. The original input stays readable after return. Choosing
a synchronous operation avoids a job handle for this caller. An asynchronous
variant would have to retain both buffers [through completion](compute.md#6-put-the-work-on-a-gpu).

## Control the exchange

If a particular device warrants tuning, replace only the implementation
of `run`. Keep the same public signature. This alternative uses one group
per square tile and a callback for every lane, including padding lanes.

```text
import std.compute.{DeviceMatrix, DeviceError, transpose_tiles, store}

pub fn run(src: DeviceMatrix[F32], mut dst: DeviceMatrix[F32])
    -> Result[Unit, DeviceError] {
    transpose_tiles(src, mut dst, side: 16, padding: 1, run: |lane, out| {
        let x = lane.load_or(0.0)
        let tile = lane.stage(x * x)
        store(mut out, tile.at(lane.col, lane.row))
    })
}
```

`side` determines both the group extent and the step between groups. The
caller cannot accidentally change one without the other. `padding` adds
unused cells to each **physical** row of scratch, not to the logical grid.
Here the group needs 16 × 17 floats (1,088 bytes), rather than 1,024 bytes.
The launch must reject unsupported dimensions or storage demands.

- `lane.load_or` reads the lane's source cell or supplies the fallback
  without forming an out-of-range address. The source is read-only.
- `lane.stage` publishes one value per lane into group-local storage and
  synchronizes the group before returning a read-only tile. Its first index
  is the row. Reading at `(col, row)` selects the other lane's value. The
  tile cannot escape the group or be overwritten while in use.
- `out` is an exclusive output slot supplied by the traversal, not a mutable
  reference to the matrix. Each valid output has one writer. A padded slot
  discards its store. The input and output masks are **different**.

For the five-column, three-row input, lane `(col: 1, row: 4)` has no input.
It still publishes padding, then reads tile row 1, column 4 (input `10`)
and writes `100` at output row 4, column 1. Returning early because row 4
is outside the input both skips a required store and bypasses a collective.
Reject that edit even if the branch lives in an imported helper. The public
interface must preserve which calls require group participation. This
review grammar does not check that property.

For tile `(bx, by)` and lane `(x, y)`, the output column and row are
`by * side + x` and `bx * side + y`. Division and remainder recover the
unique group and lane. A valid output therefore reads a valid source at
the reversed coordinates. No second barrier is needed here: the tile is
read-only after publication, never reused, and separate from the output.
Reusing scratch for a second tile would require all readers to finish first.

## What earns a place?

Keep the shape-changing view separate from physical materialization. Prefer
the direct library call for a device-resident result. The [Metal controls](../comparisons.md#does-a-tile-earn-its-barrier)
did not establish a consistent advantage for exposing padding or staging
to an application. Treat the last interface as a library implementation
experiment, not a new language primitive or a general kernel design. It
encodes the transpose permutation itself. A stencil that needs neighboring
tiles is a different contract.
