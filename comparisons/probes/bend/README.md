# Bend 2 affine kernel

Focused kernel for the shared selection program, plus an affine refusal/retry
witness. This is a probe, not one of the full CLI ports: Bend 2 has no reference
type, so the shared records/recovery and retained-view drivers have no Bend form.

## Run

Bend 2.0.37 (2026-10-17), installed from the project's official sha256-verified
script, on macOS arm64. The interpreter checks a file and normalizes `main`; the
optional `-o` route emits one C file compiled by clang.

```sh
bend kernel.bend      # expect (Tally{2, 30, 2, 4}, Tally{1, 20, 1, 2})
bend refusal.bend     # expect 107
bend controls/reuse_type.bend        # expect the affine reuse rejection
bend controls/local_match.bend       # expect the local-scrutinee rejection
bend controls/annotate_required.bend # expect the inference rejection
```

`kernel.bend` reproduces the shared probe agreement: at minimum 10, accepted
count/sum/checksum/accounting calls are `2/30/32/4`; at minimum 20 they are
`1/20/21/2`. The tally records kind and value sums separately, so its checksum is
`sum + kinds`. Rejected and accepted slots are destroyed by the pattern match that
opens them; no destructor hook runs.

## What the kernel qualifies

- `Data` versus `Type` kinds: `Msg` is reusable data, `Slot` is a single-owner
  resource. A `Type` value is consumed by the match that inspects it, and the
  language rejects reuse of the same owner.
- Selection and accounting over an affine list, including reading both payload
  fields after two accounting calls, without any reference or copy of the slot.
- `refusal.bend`: a generic refusal carrier parameterized by an arbitrary kind
  quantity. The rejected `Fail` holds the actual affine owner, and the retry that
  follows is an ordinary second offer of that same value.

The kernel uses no IO, parallelism, proofs, or arrays, so it says nothing about
those parts of Bend 2.

## What the port cannot express

- **No borrowing.** There is no reference or loan type; a read of an owned array
  returns the array beside the element, and inspecting a `Type` value consumes it.
  The shared `recover`-without-clone, retained-input, lease-refusal and stale-view
  drivers all depend on a descriptor/loan distinction Bend does not have. A caller
  that needs to test and then use a value must either thread it back out or rebuild
  it after the match.
- **No destructor hook.** Affine values are freed by the match that opens them, and
  only reusable `Data` is reference counted. There is no user Drop, so returning a
  pooled resource from its lease has no Bend equivalent; resources use explicit
  affine handles and effects instead.
- **No traits and no inference.** Generic code is parameterized by explicit kind
  quantity, and each call restates quantity and type (`offer(&1, Slot, 0n, s)`).
  A `Type` value used from a plain pattern field rejects; reusable use needs a `+`
  binder or pattern field. Every literal needs an argument-compatible annotation.
- **Match restrictions.** A `match` scrutinizes a parameter or field, not a local
  binder or computed value; branching on a comparison needs a named helper.
  Termination is mandatory and mutual recursion is disallowed, so the pipeline's
  outer read loop would need explicit fuel.
- **Representation.** Numbers are `Nat`, `U32` and `F32`; there is no `U64`, `I64`
  or `F64`. Strings are character lists and arrays are power-of-two sized. IO is a
  monad with affine opaque handles; the CLI's byte-level parsing and JSON
  observations would be a rewrite with different costs.

## Recorded rejections

The controls keep their exact diagnostics: reuse of a `Type` owner
(`consumed more than once`), matching a local binder (`a match cannot scrutinize a
local binder: give it its own def`), and an unannotated constructor
(`an annotated term (cannot infer)`). These are the language's intended rules, not
compiler bugs or evidence about Vero.

No performance, parallelism, proof, allocation-bound or soundness claim follows.
Bend 2's README targets (C-speed, GPU scaling, checker speed) were not measured, and
this kernel does not exercise `!` parallel calls, `LAWS.bend`, or the GPU route.
