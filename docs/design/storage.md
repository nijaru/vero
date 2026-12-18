# Who owns the next frame?

A simulation keeps particle records. A display needs one scaled velocity per
particle, in order. It must not change the simulation. This is the [velocity
exercise](compute.md) with a real storage decision: does the display keep a
frame, overwrite its last one, or consume several temporary columns together?
These are alternative paper implementations. `Particle` exposes `vx: F32`.

## Start with an independent result

```text
import simulation.Particle
import motion.gain
import std.list.List
import std.memory.StorageError

pub fn frame(rows: [Particle], factor: F32) -> Result[List[F32], StorageError] {
    rows.map(|p| gain(p.vx, factor))
}
```

The caller can queue the result and advance the simulation immediately.
The output owns its storage. No allocator parameter, region name or layout
annotation appears in the model. `map` reserves its output before computing
any element. This is the default when the lifetime is not otherwise known.

## The display already has storage

```text
import simulation.Particle
import motion.gain

pub fn draw(rows: [Particle], factor: F32, mut pixels: [F32])
    -> Result[Unit, LengthError] {
    rows.map_into(mut pixels, |p| gain(p.vx, factor))
}
```

`draw(rows, factor, mut pixels)?` reuses initialized storage. A length mismatch
must leave **all** of `pixels` unchanged and call the transform zero times.
Check both lengths before the first write. A zip that silently stops at the
shorter input fails this contract. On success each element is overwritten
once. The traversal allocates nothing. This callback cannot fail; a fallible
transform would need a separate decision about partial writes.

A destination overlapping a live input is invalid, even if one particular
loop order happens to work. To update a velocity column in place, use the
[ordinary mutable loop](compute.md#3-reuse-storage-instead). Do not add a
second name for the same exclusive storage. A display still reading last
frame's buffer must finish first or provide a different buffer.

If the display must keep reading the previous picture, [compare owned
frames with a bounded pool](live-frame.md). A held frame can prevent
reuse of a single slot without preventing the simulation from advancing.

## Several intermediates die together

Now a compositor needs two layers with different gains at once. Keep one
contiguous velocity column while they run. The caller supplies a frame
arena with a hard payload limit. Nothing in `Particle` has to change.

```text
// projection
pub fn velocities(rows: [Particle], scratch: Arena)
    -> Result[view [F32], StorageError] from(scratch) {
    rows.map_in(scratch, |p| p.vx)
}
```

```text
// display
import projection.velocities
import motion.gain

pub type Show = fn([F32], [F32]) -> Unit

pub fn layers(rows: [Particle], scratch: Arena, low: F32, high: F32, show: Show)
    -> Result[Unit, StorageError] {
    let speeds = velocities(rows, scratch)?
    let dim = speeds.map_in(scratch, |v| gain(v, low))?
    let bright = speeds.map_in(scratch, |v| gain(v, high))?
    show(dim, bright)
    Ok(())
}
```

`velocities` allocates a **snapshot**, not a strided view of the records.
After the call, editing `rows` is legal and does not change the snapshot.
`from(scratch)` protects the arena instead. Multiple live results can share
it because each reservation takes a fresh disjoint range. The allocator
updates its own cursor. A read handle does not promise purity or concurrent
safety; this arena is local and does not publish `Share`.

`reset(mut scratch)` reclaims the entire arena. Reject reset if a view will
be read afterward, including through a wrapper or a worker. Reject returning
an arena view from a helper that created the arena locally. Returning a
copied scalar is fine. Ending a view does **not** restore capacity. If a
second reservation fails, the first stays valid and its bytes remain charged.
Reset when the frame ends, including after a failed `layers` call, not
after each helper. `show` runs only after both layers succeed. It cannot
retain a layer. This version reserves three columns of `rows.len()` floats.
If only two outputs are needed, mapping straight from rows twice saves the
snapshot storage. If consumers run one at a time, reuse one destination
instead of allocating each layer from the arena.

A frame owner with a dedicated arena can reset it on both paths without
special cleanup syntax. Save the outcome **before** propagating it:

```text
import display.{Show, layers}

fn render(rows: [Particle], mut scratch: Arena, show: Show)
    -> Result[Unit, StorageError] {
    let outcome = layers(rows, scratch, 0.5, 1.5, show)
    reset(mut scratch)
    take outcome
}
```

This works because neither `Unit` nor `StorageError` holds a view of
`scratch`. Putting `?` on `layers` would skip reset on refusal. Returning
a layer instead of `Unit` would invalidate this cleanup strategy.

### What does a limit buy?

For this draft `Arena.bounded(bytes: 256)?` obtains the backing once. Its
aligned payload holds 64 `F32` values, never 65, even if the host allocator
rounds up. Metadata and backing allocation overhead are not part of the
payload budget. No growth or fallback allocation. Check size arithmetic,
alignment padding and remaining space before invoking the transform. Charge
the reservation before the first callback, so a nested allocation cannot
claim the same space. Refusal consumes no bytes and runs no callback.

Keep this projection limited to plain numeric storage. For an open file,
[reserve the buffer before moving the owner](owners.md). The [existing request arena](../specimens/request-arena/README.md)
is the counterexample to generalizing cheap reset to arbitrary owners.
The [dashboard](lines.md#keep-the-first-report-during-the-next-refresh)
clears a collection of owning strings, not a raw arena. Clearing drops
the keys or first transfers them out. Rewinding a cursor would do neither.

## Pick layout separately

For a single pass, project `p.vx` directly while computing the output.
For several passes, compare packing once with scanning the original records
repeatedly. If the simulation already keeps a contiguous velocity column,
use it directly and honor its underlying table loan. Never let a cheap
field read silently allocate an entire column. A packed snapshot and a live
column also behave differently when the simulation advances.

The [reference run](../comparisons.md#is-the-allocator-or-the-layout-doing-the-work)
favored direct row access for one pass and packing once for four. The
arena's reason to exist here is a predictable budget and reclamation point,
not a general speed claim. The operations change the destination contract,
not the arithmetic. None requires allocator syntax in ordinary functions.
