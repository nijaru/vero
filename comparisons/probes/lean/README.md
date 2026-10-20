# Lean selection and sharing kernel

This probe compares ordinary Lean programming with the [shared selection kernel](../README.md).
It is not a records/pipeline CLI port, a theorem-proving exercise, or a performance
benchmark.

## Run

Qualified on macOS arm64 on 2026-10-20 with Lean **4.35.0**, source commit
`eb6cafb7290e8bd5f2937522d8d804f58f02bafc`. The official
[darwin_aarch64 release archive](https://github.com/leanprover/lean4/releases/tag/v4.35.0)
had SHA-256 `c0c6f34f35ba1dcc5c4a5fd106fefab9eb5e8469712624dd2c868d51b63177c2`
(`lean-4.35.0-darwin_aarch64.tar.zst`).

Put `lean` and `leanc` from the same release on PATH; only the bundled standard
library is needed.

```sh
lean --version
out=$(mktemp -d)
comparisons/probes/lean/test.sh "$out"
```

The script elaborates [Kernel.lean](Kernel.lean), emits C, then builds and runs it
with `leanc -O0` and `-O2` (bundled Clang 23.1.0 in the qualified release).
These flags vary C optimization, not Lean's own IR optimization or the prebuilt
runtime. Both native executables must produce exactly:

```text
2/30/32/4
1/20/21/2
107
reuse 108
snapshot 10 99
```

## What this exercises

- A generic `Selector S` typeclass and a selected-item-returning helper
  `select : S → Msg → Option Msg`. Two named accounting calls precede reading
  both selected fields. The two thresholds reproduce count/sum/checksum/calls.
- A generic `Except α α` refusal carrier. The rejected value is offered again,
  not reconstructed. Mutating the returned `IO.Ref` changes the original cell
  from 7 to 107, exposing actual alias identity rather than record equality.
- Unrestricted reuse: another alias can mutate that same cell to 108. This is
  an accepted program, not a missing negative control. The carrier does not
  confer unique ownership or prevent use after an offer.
- Array snapshot semantics: updating the second element yields 99 while the
  retained earlier array still contains 10. This observes values, not allocation
  counts or whether a particular update reused storage.

The program uses ordinary definitions, loops, typeclasses and IO without user
proofs, `unsafe`, foreign code or extra packages.

## Why Lean is not another Bend 2

[Bend 2's probe](../bend/README.md) separates affine `Type` from reusable `Data`;
its affine owner reuse control rejects. Lean's ordinary values are reusable.
Its [reference-counted runtime](https://lean-lang.org/doc/reference/4.35.0/Run-Time-Code/Reference-Counting/)
can reuse storage and update unique arrays/strings in place, copying when shared.
Compiler borrowing analysis reduces reference-count operations; that is not
Vero's source-level exclusive-loan contract. No allocation or speed comparison was
measured here.

Lean also has real resource cleanup. Its runtime closes file handles when the last
reference disappears. The pinned
[`IO.FS.withFile` implementation](https://github.com/leanprover/lean4/blob/eb6cafb7290e8bd5f2937522d8d804f58f02bafc/src/Init/System/IO.lean#L960-L971)
explicitly permits the handle to escape the callback, keeping the file open.
That differs from Vero's lexical owner cleanup and tracked backing loans; it is
not evidence that Lean lacks cleanup or that callback return always closes a file.

This kernel implements no borrowed scratch buffer, retained mutable view,
borrowed-resource destructor, flush/retry protocol or file adapter. It establishes
neither those guarantees nor their impossibility in a larger Lean library. It does
not qualify the full 45-case CLI corpus, Vero execution, dependent proofs, concurrent
resource use, native OOM handling, soundness or comparative performance.
