# Granule linear/graded kernel

Focused kernel for the shared selection program plus an affine refusal/retry, using
Granule's linear types and graded modalities. `Slot`, `List Slot`, `Tally` and
`Pending` are linear; reusable scalar configuration is explicitly graded. This is a
probe, not a CLI port: there is no reference or borrow type.

## Run

Granule 0.9.6.0, macOS arm64 release binary, with the distribution's `StdLib`
directory available. Set `GRANULE` to `gr` and `GRANULE_STDLIB` to that directory.

```sh
out=$(mktemp -d)
GRANULE=/path/to/gr GRANULE_STDLIB=/path/to/granule/StdLib \
    comparisons/probes/granule/test.sh "$out"
```

The script checks and evaluates `Kernel.gr`, compares the three observations, and
confirms that `controls/Reuse.gr` is rejected for using a linear `Slot` twice.

Expected:

```text
Outcome (Tally 2 30 2 4) (Tally 1 20 1 2) 107
```

## What the kernel qualifies

- Linear data fields: `Slot`, `Msg`, `List Slot`, `Tally` and `Pending` are consumed
  exactly once. `dup : Slot -> (Slot, Slot)` fails with `Linear variable 's' is used
  more than once`.
- Graded reuse: the selection minimum is `Int [0..∞]`, and `Msg` fields are graded
  `[0..∞]`, so accounting can read both fields after selection without copying the
  slot. A plain linear `Int` cannot be used twice.
- Refusal and retry: `Pending` carries the actual `Slot` owner through `Rejected`,
  and `retry` offers the same value again before consuming it on acceptance.

## What it cannot express

- No shared or exclusive reference type; retained views, lease invalidation,
  in-place recovery and stale-view controls have no source form. A graded `Msg`
  field is reusable data, not a loan.
- Linearity constrains consumption, not destruction. The interpreter/GC reclaims
  values; there is no destructor hook, lexical cleanup order, or borrowed-resource
  publication. Effects and coeffects are not used by this kernel.
- Graded fields are needed to make scalar configuration reusable. There is no
  trait system or associated families equivalent to Vero's `Drop`/`Lender`, and no
  generic ownership abstraction beyond explicit modalities.
- The kernel uses the interpreter route only; no native code generation,
  allocation bound or performance claim is made.

No Vero execution or soundness claim follows. The control is a type-check rejection,
not a runtime check.
