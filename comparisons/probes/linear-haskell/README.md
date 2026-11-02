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

## Boundaries and untested abstractions

- This kernel has no shared/exclusive reference API or retained borrowed view. It
  does not qualify lease invalidation, in-place recovery or stale-view controls.
  A `Msg` copy is data, not a loan, and cannot be invalidated by ending a lease.
- Linearity alone does not supply lexical destruction. `Slot` here is reclaimed by
  the GC; the probe provides no destructor ordering or borrowed-resource publication.
  An explicit linear resource protocol would be a separate comparison.
- Per-element ownership survives only while the container's fields are linear
  (H98 data fields are linear by default). A `%'Many` field or an unrestricted
  container erases that guarantee.
- Multiplicity-polymorphic arrows and fields are built into GHC. The separate
  `linear-base` library supplies useful abstractions such as `Ur`/`Unrestricted`,
  not the underlying ability to write generic multiplicity-polymorphic functions.
  GHC's [9.14.1 guide](https://downloads.haskell.org/ghc/9.14.1/docs/users_guide/exts/linear_types.html)
  still calls this support incomplete and experimental, including unsupported
  multiplicity multiplication (source rechecked 2026-11-02). This kernel does not
  qualify a broader generic resource library.
- Haskell classes and associated type families provide generic interfaces; they
  are not absent. This probe does not establish Vero-style implicit `Drop` or
  origin-indexed lending contracts from them.

No performance, soundness, allocation-bound or Vero-execution claim follows. The
control is a compile rejection, not a runtime check.
