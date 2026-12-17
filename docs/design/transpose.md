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

## Extract the exchange

This experiment uses a [separate grammar overlay](transpose.lark).
Ordinary callbacks don't need a workgroup participation rule.

Move the tile access into another module. A caller should know whether it
can call a helper inside `if lane.has_input` without opening that module.
Try one marker on the function that requires everyone to participate:

```text
// exchange
import std.compute.Lane

pub fn square(x: F32) -> F32 { x * x }

pub collective fn across(lane: Lane, x: F32) -> F32 {
    let tile = lane.stage(x)
    tile.at(lane.col, lane.row)
}
```

```text
// caller
import exchange.{square, across}
import std.compute.{DeviceMatrix, DeviceError, transpose_tiles, store}

pub fn run(src: DeviceMatrix[F32], mut dst: DeviceMatrix[F32])
    -> Result[Unit, DeviceError] {
    transpose_tiles(src, mut dst, side: 16, padding: 1, run: |lane, out| {
        var value = 0.0
        if lane.has_input {
            value = square(lane.load_or(0.0))
        }
        let result = across(lane, value)
        store(mut out, result)
    })
}
```

`collective` means **every lane in this workgroup must reach this call
together**. It does not require equal arguments, synchronize different
groups or by itself insert a barrier. `across` returns one scalar per lane,
not a view into scratch. The launch still happens once on the host. `run`
is an ordinary function because the traversal supplies group participation
inside its callback, not at the host call site.

| Edit | Proposed behavior |
| --- | --- |
| Compute `square` only for valid inputs, as above | Accept. All lanes rejoin before `across`. |
| Move `across` into that `if`, or return early from individual lanes | Reject at the call: **`across` needs the whole group; `lane.has_input` can differ. Choose the value inside the branch and exchange it afterward.** |
| Put a separate call to `across` in each arm | Reject. Equal call counts do not make two call sites one rendezvous. |
| Guard the call with a decision known to be identical across the group | Accept for participation. The caller must still meet the output contract. |
| Hide `across` in a plain wrapper | Reject in the wrapper. Mark the wrapper `collective` or move the exchange back to its caller. |
| Add staging to an ordinary exported helper | Reject in the defining module. Adding `collective` changes what existing callers may do. |

The traversal's `run` parameter expects a `collective fn(Lane, mut Slot) -> Unit`.
The literal gets that context. A plain device function can run there, but a
collective function cannot be passed as an ordinary `fn` or `shared fn`:
repeatability and concurrent safety do not promise that every lane calls it.
The callback still needs a device-safe environment and disjoint output slots.
The same check applies through generic forwarding. Neither a lane-dependent
loop count nor a possible lane-local failure may skip a required exchange.

**What this leaves out.** A wrapper taking `enabled: Bool` cannot assume
all lanes received the same flag, even when one caller passes a constant.
Keep that decision at the call site where the group-wide fact is known.
The [WGSL control](../comparisons.md#can-a-helper-hide-a-barrier) accepts
more programs by tracking which parameters must agree. Revisit an explicit
parameter contract if real helpers repeatedly force callers to duplicate
the branch. Do not add one to every boolean parameter.

Inferring everything from bodies would make a private edit change an
importer's obligations. Requiring every helper with a `Lane` parameter to
be collective would forbid a simple lane-local load in a branch. The
marker distinguishes those cases without changing the syntax of `square`.
This is a proposed boundary, not a uniformity checker.

## Which device contracts are in scope?

For the [fourth safety gate](../design-witnesses.md#gate-4-gpu-access-through-quiescence),
the working library owns launch geometry. For a 3-row, 5-column input
and a side of 2, it needs three groups across and two down. Two across
is a refusal before launch. A 3-by-3 group with stride 2 can overlap the
next group's writes. A guard that skips the origin avoids that race but
still misses a required output. The coordinate control checks these
separately. Neither successful completion nor an initialized destination
proves that the algorithm wrote every intended cell.

The simple element operation gives each invocation only its own
exclusive sample. A helper requiring a neighboring mutable lane or
reading the entire overlapping buffer cannot be supplied with that
argument. The higher-level transpose reads a separate immutable source.
These restrictions avoid claiming a general checker for arbitrary index
expressions. Keep raw grid partitioning, arbitrary shared-memory kernels,
public zero-initialization promises for opaque records and user-defined
coordinate proofs outside this candidate. The tile experiment above
doesn't establish them. Device loss and safe retirement are [separate
obligations](compute.md#who-can-recycle-the-buffer).

## What earns a place?

Keep the shape-changing view separate from physical materialization. Prefer
the direct library call for a device-resident result. The [Metal controls](../comparisons.md#does-a-tile-earn-its-barrier)
did not establish a consistent advantage for exposing padding or staging
to an application. Treat the last interface as a library implementation
experiment, not a new language primitive or a general kernel design. It
encodes the transpose permutation itself. A stencil that needs neighboring
tiles is a different contract.
