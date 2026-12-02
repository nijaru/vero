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

The selection kernel uses no IO, parallelism, proofs, or arrays. The separate
laws probe below exercises frontend proof checking, not independent kernel validation.

## Laws/proofs workflow

On 2026-11-06, Bend **2.0.37** on macOS arm64 accepted
[laws/PROOF.bend](laws/PROOF.bend), filling three declarations in
[laws/LAWS.bend](laws/LAWS.bend) about the existing `refusal.bend` program:

- Zero capacity returns the input in `Fail`, for every admitted quantity, type
  and value.
- Nonzero capacity returns the input in `Done`, with the same generic domain.
- Refusal followed by retry produces `U32.add(id, 100)`, for every id. This is
  Bend's fixed-width operation, not unbounded addition or Vero's trapping policy.

All three proof bodies use definitional reflexivity (`{==}`). They are not an
induction, automated proof-search, or proof-maintenance benchmark. The generic
claims concern Bend values; they do not establish native handle identity or
Vero's borrowing and Drop behavior.

From this directory, with the pinned binary on PATH:

```sh
BEND_NO_TELEMETRY=1 bend laws/PROOF.bend --check-only
# ALL PROOFS CHECK
# Use --verdict for mathematical validity.
```

Export with `-o PATH.bendtt` also succeeded; inspection found the three quantified
statements and their proof bodies. This exercises translation, not its correctness.

That second output line matters. **Independent `--verdict` validation was not run.**
There was no cached BendTT kernel or available Lean 4.34.0 toolchain. In this
release, a cache miss builds that kernel with exactly Lean 4.34.0, or an existing
kernel can be selected through `BENDTT`. Neither setup nor installation was
performed. Even a successful verdict would not prove source-to-BendTT translation
or native backend correctness. See the pinned
[verdict implementation](https://github.com/bendlang/bend/blob/4ff8545f19b09b7d2b8ca2303668100eac8efd66/bend2/safe.ts)
and [guide](https://github.com/bendlang/bend/blob/4ff8545f19b09b7d2b8ca2303668100eac8efd66/guide/GUIDE.md).

### Executed editing controls

Disposable copies kept the laws and proofs fixed unless the control explicitly
changed a proof or entry point. These are observations of 2.0.37, not promises
about later releases:

| Change | Observed result |
|---|---|
| Return `Done` instead of `Fail` at zero capacity | Proof gate exits 1; diagnostic distinguishes `Done{item}` from `Fail{item}` |
| Retry with zero capacity instead of one | Proof gate exits 1; diagnostic distinguishes `id` from `U32.add(id, 100)` |
| Run that broken retry application instead of its proof gate | Exits 0 and prints `7`, rather than the original `107` |
| Extract the zero-capacity result into a generic helper | Same three laws and unchanged proof bodies pass, exit 0 |
| Leave laws unfilled or a proof body as `?TODO` | Exits 1 as incomplete |
| Replace a proof with `?refusal_goal` | Exits 1 with the expected goal, local context, definition and source span |
| Omit the laws import from entry `PROOF.bend` while sibling `LAWS.bend` exists | Exits 1: `PROOF.bend must import ./LAWS.bend` |
| Check entry `CHECK.bend` with no laws import, while sibling laws exist | Exits 0 with `ALL PROOFS CHECK`; those laws are outside its checked graph |
| Add an unused `@unsafe` identity function to the imported implementation | Proof gate exits 1; the ordinary application still exits 0 and prints `107` |

The gate must name the intended entry and import graph: ordinary execution does
not discover sibling laws automatically. The filename safeguard is not protection
against deleting or weakening the specification. Bind acceptance to the intended
claims and audit their dependencies. Goal diagnostics help repair proofs, but do
not show that the claims capture all intended behavior.

This supplies a small authoring/refactoring observation, not a comparative
human/agent usability study, independent mathematical validation, or a proof of
Vero's checker, lowering, runtime or resource semantics.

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
- **No traits; limited inference.** Generic code is parameterized by explicit kind
  quantity, and each call restates quantity and type (`offer(&1, Slot, 0n, s)`).
  A `Type` value used from a plain pattern field rejects; reusable use needs a `+`
  binder or pattern field. Every literal needs an argument-compatible annotation.
- **Match restrictions.** A `match` scrutinizes a parameter or field, not a local
  binder or computed value; branching on a comparison needs a named helper.
  Proof-eligible definitions require checked termination and disallow unrestricted
  mutual recursion, so a proof-eligible outer read loop needs explicit fuel.
  `@unsafe` definitions can run without that check, but disqualify the proof graph.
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

No performance, allocation-bound or whole-system soundness claim follows from
these selection and proof controls. The selection kernel does not exercise `!`
parallel calls or the GPU route.

## Native CPU and Metal reduction

[`square_reduce.bend`](square_reduce.bend) recursively splits 1,024 inputs and
sums their scaled squares modulo 2³². Its `!` call uses the same recursive
function for CPU and GPU execution; the workload generates its inputs rather
than borrowing a caller's array. On 2026-12-02 UTC, Bend 2.0.37 on macOS arm64
(Apple M3 Max) produced a Metal library and both native executions printed
`3211138560`, which matched an independent integer calculation. `--gpu on`
requires a usable GPU on this pinned build; a default invocation can fall back.

```sh
work=$(mktemp -d)
BEND_NO_TELEMETRY=1 bend square_reduce.bend -o "$work/square"
"$work/square" --gpu off
"$work/square" --gpu on
rm -r "$work"
```

This verifies the placement control and arithmetic on one Mac. It is not a
performance comparison, a CUDA run, a proof check, or evidence for operations
on shared mutable storage.
