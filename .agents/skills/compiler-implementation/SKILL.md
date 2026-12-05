---
name: compiler-implementation
description: Use when implementing or qualifying accepted Clean-Slate Vero behavior in the frontend, checker, lowering, runtime, standard library, CLI, or diagnostics; not for choosing language semantics or documentation-only cleanup.
---

# Implement accepted Clean-Slate language contracts

## Select a dependency-closed slice

Read the affected [specification chapters](../../../docs/spec/README.md),
[standard library contracts](../../../docs/stdlib.md),
[witness outcomes](../../../docs/design-witnesses.md),
[complete specimens](../../../docs/specimens/README.md), and
[delivery sequence](../../../docs/roadmap.md#clean-slate-vero-implementation-and-qualification).
Paused V1 records ([V1 language reference](../../../docs/language.md),
[V1 compiler semantics](../../../docs/compiler-semantics.md),
[V1 backend](../../../docs/backend.md), and
[V1 conformance](../../../docs/conformance.md)) are historical reference for the
paused prototype only; never treat V1 behavior as Clean-Slate support or record
Clean-Slate progress in paused V1 files.

Before choosing or resuming a milestone, check the current delivery priority,
the last verified result, and the remaining gap. Name the exact Clean-Slate
source route and observable success, rejection, and cleanup behavior. Identify
missing parser, checker, lowering, runtime, and standard-library dependencies
before selecting a slice. A smaller real caller may qualify its route without
qualifying a larger specimen. If an observable contract is ambiguous or
conflicts with a required program, resolve it at its owner using
[language-contracts](../language-contracts/SKILL.md).

## Preserve one authoritative checked program

- Resolve semantics in [one authoritative checked program](../../../docs/spec/09-representation-and-tooling.md#one-authoritative-checked-program)
  before lowering. Never recheck generic bodies per specialization, grant
  private-body privileges, reconstruct semantics from source text, or provide
  partial execution fallbacks.
- Check generic definitions once against declared bounds and public interfaces.
  Preserve actual owners, backing loans, initialization joins, protected
  outgoing payloads, and cleanup/cancellation lifecycles. Do not fabricate
  ownership or mask missing proof with blanket `Copy`, borrow-free restrictions,
  implicit cloning, boxing, or allocation.
- Trace any precision failure to the contract, API, or checker representation
  before changing semantics. Refactor inadequate machinery rather than layering
  workarounds; remove superseded proof paths once their responsibilities migrate.
- Keep frontend, checker, lowering, runtime, standard library, and CLI aligned.
  Do not add compatibility modes or aliases for retired V1 syntax or flags.

## Qualify the delivered route

Qualify Clean-Slate work through the
[specified tooling routes](../../../docs/spec/09-representation-and-tooling.md#project-and-target-selection):
`vero check`, `vero build`, `vero run`, `vero test`, `vero fmt`, and
`vero inspect` (using `vero.toml`, `--manifest`, standalone single-file mode,
`test "name"`, `*_test.vro`, and `--message-format json`). Run
`python3 tests/check_docs.py` whenever documentation changes.

- Add or update tests for named risks, not quotas. Intended negative cases are
  checker-only and must reject for the intended rule and causal span, not for
  unsupported syntax. Never native-execute unsafe or intended-rejection programs.
- Exercise real CLI entry points and cross-module boundaries, including the
  positive and rejection witnesses for all four
  [cross-module soundness gates](../../../docs/roadmap.md#language-design-review).
- Update [roadmap](../../../docs/roadmap.md) for delivery progress and remaining
  dependencies, and update the affected
  [comparison row](../../../comparisons/README.md#compare-by-workload) when a
  slice changes a compared route. Witnesses specify expected outcomes; never
  report them as execution evidence without real passing runs.
- Report unrun tools or platforms honestly and never weaken assertions or
  advance qualification checkpoints through prose.
