# Physics table

[main.vro](main.vro) advances two particles in a columnar table and
computes half the sum of squared velocities. A separate transform
doubles the velocity samples and returns them to the host.

## Expected behavior

The position step produces positions `1.0` and `3.0`. The fixed-tree
reduction returns `10.0`, and the completed mapping is `[4.0, 8.0]`.
The CPU always runs. The program repeats the same checks on each
available GPU or TPU target returned by discovery. An admission or
execution failure propagates to the entry point.

To run the same fixture on the CPU and at most one accelerator, replace
the accelerator loop with a single optional target check.

```vero
var targets = compute.accelerators()
match targets.pop() {
    Some(target) => verify(target, velocities, twice) catch e => fail e,
    None => {},
}
```

## Rejection

Insert this line in `main` immediately after the `velocities` binding.

```vero
particles.push(Particle { x: 0.0, vx: 0.0 })
```

Growth can invalidate the live column view that the subsequent calls
use, so this `push` rejects. Once all column views have had their last
use, copying a scalar with `let v = p.x[i]` leaves no continuing loan.
The final `push` in the program succeeds while the copied `v` is still
available.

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
[Mapping to a host result](../../stdlib.md#mapping-to-a-host-result)
