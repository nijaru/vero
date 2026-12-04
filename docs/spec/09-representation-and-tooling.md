# 9. Checked Representation, Optimization, and Tooling

## One authoritative checked program

The frontend produces one checked program shared by inspection and lowering.
It records the facts needed to preserve source behavior across backends.

- **Declarations and types.** Resolved identities, symbolic types, origins,
  bounds, associated equations, and published properties including
  `Copy`, `Send`, `Share`, `Transfer`, variance, `Uninhabited`, and
  `Drop`. Inline `some` and callable parameters have elaborated,
  inference-only binder identities. Opaque results carry their expanded
  capture lists, including the signature-derived expansion of `opaque[..]`.
- **Calls and access.** Argument preparation in source order, shared input
  borrows, exclusive reborrows and reservations, defaults, and `dyn`
  coercions. Place projections, readiness, origin and loan proofs, closure
  capture order, public disjoint splits, and bounded outcome-conditioned
  transfer summaries with their refinement and invalidation points.
- **Control and cleanup.** Outgoing values, lexical exit schedules,
  reached `defer` bodies and their late-use slot access, destruction of
  initialized owners, and required scope drain. The checked schedules
  identify when each action runs on every applicable exit.
- **Staging and placement.** Checked scalar intrinsics, symbolic bounds and
  refinements for `comptime` branches and loops, operational ceilings,
  memory spaces, and structural transfer proofs for values and environments.

Lowering may introduce internal IR stages, substitute concrete types and
consts, and expand checked static control within its budgets. It consumes
resolved facts without recovering semantics from source or checking a
generic body again. Runtime layouts erase origins while preserving the
access, representation, and cleanup obligations they justified. Build
mode, optimization flags, and cache hits preserve source acceptance and
observable behavior.

## Operational aliasing and optimization boundaries

Optimizer attributes such as LLVM `noalias` and `readonly` require
proof from the checked contract, representation, and runtime together.
Reservations, interior mutation, and foreign access can invalidate
assumptions based on a reference type alone.

Read-only access, `Copy`, and an uninhabited error do not establish
purity or safe speculation. Checked arithmetic can trap. For example,
`(MAX + 1) - 1` cannot fold to `MAX` when the addition overflows.
Relaxed numerics, fusion, recomputation, and parallel execution must
respect the operation's published permissions, effects, and observation
order. See [operational ceilings](08-concurrency-and-compute.md#operational-ceilings).

Hosted allocations may be elided, combined, or stack-placed while
preserving checked borrowing, value semantics, and observable destruction
order. Contingent OOM on remaining allocations may change. Deterministic
overflow refusals and negative-input traps remain, as does the guarantee
that a covered insertion needs no new backing allocation.

Safe references, raw pointers, uninitialized storage, foreign memory,
and MMIO have separate access and representation contracts. Portable
Vero types acquire a C or Rust ABI only through an explicit representation
contract.

## Bounded checking and diagnostics

Use finite published bounds and the polynomial loan analysis in
[Chapter 2](02-ownership-and-borrowing.md#bounded-loan-analysis).
Keep place projections finite and outcome refinements flat, tracking one
result discriminant per summary without enumerating products of cases.
Check each generic or static loop body once. Bound constant evaluation,
type normalization, and generated code with separate deterministic
limits. Report limit exhaustion distinctly from invalid source.
Unsupported language features and toolchain or target failures also
have distinct diagnostics.

Give the relevant spans, checked operation, and earliest actionable
conflict. Diagnostics should explain these cases directly.

- **Reference operand.** Identify whether bare `p` acquires the descriptor,
  `mut p.*` reborrows its referent, or `mut p` borrows the writable
  descriptor slot. Name the selected input contract and any loan that
  prevents the intended operation.
- **Deferred readiness.** Point to registration, the deferred use and its
  cleanup position, and the exit path with the incompatible move, missing
  initialization, or outstanding loan. Include an outgoing loan or
  outstanding task when it keeps the conflict live.
- **Ambiguous origin.** List the competing input origins and the affected
  output. Show where to name the intended origin and explain any missing
  outlives bound. A static input does not break a tie between non-static
  candidates.
- **Placement or expansion.** Identify the first unsatisfied public
  capability or proof. For a budget failure, name the exceeded limit
  and the expression, declaration, or expansion responsible.

## Checked-interface inspection (`vero inspect`)

`vero inspect SOURCE` reads checked facts without native lowering or a
`main` declaration.

| Selection | Output |
|---|---|
| Default | Public declarations, public regions, exported aliases, and published structural, transfer, and operational facts |
| `--decl NAME` | One declaration, including its bounds, binder order and inference-only status, expanded opaque captures, and public summaries. Accepts `Type.method`. Private declarations are visible within the current root only. |
| `--at LINE:COLUMN` | Innermost checked source node, including applicable inferred types, method or constructor selection, access and erasure plans, capture order, static refinements, and cleanup facts |
| `--json` | The same inspection facts as machine-readable structured data |
| `--api` | Deterministic, span-free, versioned JSON public interface for API diffing, separate compilation, and invalidation. Exclusive with `--decl`, `--at`, and `--json`. |

Use declaration-local labels for anonymous binders, with the same labels
in their bounds and capture lists. Interface output omits private body
facts and solver identities. Inspection reports the symbolic contract
independently of any favorable concrete instantiation.
