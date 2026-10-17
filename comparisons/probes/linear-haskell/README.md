# Linear Haskell kernel

Focused kernel for the shared selection program plus an affine refusal/retry.
GHC's linear arrows consume a `Slot` exactly once; the payload `Msg` is reusable
data marked with `%'Many` fields. There is no reference or borrow type, so this is
a probe rather than a CLI port.

## Run

GHC 9.14.1 with the built-in `LinearTypes`/`DataKinds` extensions; no packages
beyond `base`. The multiplicity annotations need `GHC.Exts (Multiplicity(..))`.

```sh
out=$(mktemp -d)
comparisons/probes/linear-haskell/test.sh "$out"
```

`test.sh` builds and runs `kernel.hs` at `-O0` and `-O2`, compares the three
observations, and compiles `controls/reuse_slot.hs` expecting the linearity error.

Expected:

```text
Tally 2 30 2 4
Tally 1 20 1 2
107
```

## What the kernel qualifies

- A linear list `[Slot]` consumed once; matching `Slot (...) : rest` consumes that
  element, and a second use of the same binding rejects with `Many` versus `One`.
- Refusal and retry through `Either Slot Slot`, preserving the actual `Slot` owner
  across the rejected offer and consuming it once on acceptance.
- Reusable scalar configuration (`Msg` fields, the minimum) via explicit `%'Many`
  and graded positions, while the resource itself stays linear.

## What it cannot express

- No shared or exclusive reference type, so retained views, lease invalidation,
  in-place recovery and the stale-view controls have no source form. A `Msg` copy
  is data, not a loan, and cannot be invalidated.
- Linearity constrains use, not destruction. `Slot` is reclaimed by the GC; there
  is no destructor hook, ordering guarantee, or borrowed-resource publication.
- Per-element ownership survives only while the container's fields are linear
  (H98 data fields are linear by default). A `%'Many` field or an unrestricted
  container erases that guarantee.
- There is no generic ownership abstraction over multiplicities without the
  separate `linear-base` `Ur`/`Unrestricted` library, and no trait system
  equivalent to Vero's `Drop` or associated families.

No performance, soundness, allocation-bound or Vero-execution claim follows. The
control is a compile rejection, not a runtime check.
