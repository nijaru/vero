# Physics table

[main.vro](main.vro) advances two particles in a columnar table and
computes half the sum of squared velocities. A separate transform
doubles the velocity samples and returns them to the host.

## Expected behavior

Run `vero run main.vro` here. The half-step moves the particles to `1.0`
and `3.0`. The fixed-tree reduction returns `10.0`, and the completed
mapping is `[4.0, 8.0]`. The program checks both results on the CPU, then
on each discovered accelerator. It prints nothing on success. `?` propagates
a failure from tensor construction, reduction or mapping to `main`.

Discovery currently returns at most one GPU. To select just one target
even if discovery later returns several, replace the accelerator loop with:

```vero
var targets = compute.accelerators()
match targets.pop() {
    Some(target) => verify(target, velocities, twice)?,
    None => {},
}
```

## Rejection

Insert this line in `main` immediately after the `velocities` binding.

```vero
particles.push(Particle { x: 0.0, vx: 0.0 })?
```

Growth can invalidate the live column view that the subsequent calls
use, so this `push` rejects. Once all column views have had their last
use, the table can grow. The final `push` succeeds because
`let v = rows.x[0]` copies a scalar, leaving no loan behind.

## Cost and lowering

`Particle` has no custom row `Drop` and is eligible for `Table[Particle]`.
Table traversal uses columns and row indices. The position loop walks
two disjoint, contiguous columns at unit stride.
The portable energy function specializes its compile-time branch and loop.
The fixed-tree map-reduce needs no intermediate tensor. The opaque gain
has a single transferable scalar field and can specialize without boxing
or virtual dispatch. Mapping to a host result accounts for allocation,
transfer and completion. The returned list coerces to a shared span at
`check_mapping`, and `Table.span()` exposes the named columns.
[Mapping to a host result](../../stdlib/compute.md#mapping-to-a-host-result)
