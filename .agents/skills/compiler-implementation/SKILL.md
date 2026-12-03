---
name: compiler-implementation
description: Use when implementing or qualifying accepted Vero behavior in the checker, lowering, runtime, standard APIs, diagnostics, or source migrations; not for choosing language semantics or documentation-only cleanup.
---

# Implement accepted language contracts

## Select a dependency-closed slice

Read the affected [core contracts](../../../docs/core-design.md) and
[witness outcomes](../../../docs/design-witnesses.md), then
[current support](../../../docs/language.md),
[sequencing](../../../docs/roadmap.md#readiness-and-qualification-focus), and the
relevant [architecture](../../../docs/compiler-semantics.md) or
[backend](../../../docs/backend.md) sections. The latter describe existing machinery,
not language requirements to preserve.

Before choosing or resuming a milestone, check the current delivery priority,
the last verified result and the remaining gap. A roadmap example is a probe,
not an automatic next task. If the next slice is not selected, identify the
smallest workload or measurement that could decide between the leading gaps
before starting implementation. For that decision, consult the relevant
[pinned references](../../../comparisons/README.md#compare-by-workload) using
the [comparison method](../language-contracts/SKILL.md#test-alternatives-on-comparable-programs).
Don't require a new comparison for a routine fix to an already selected route.

Before implementing a user-visible slice, check that its contract helps a real
caller. Compare the same task and a routine refactor against a simpler option or
existing idiom. Check whether either changes ownership, evaluation order, cleanup,
or the result. Scale the check to the decision; do not reopen a settled contract
without concrete evidence. If the benefit does not justify the cost, choose a
higher-value slice instead.

For everyday-use evaluation, start with the installed CLI and documented APIs
in a separate project. Preserve the first meaningful failed attempt and the
working refactor. Compare the same change and failure behavior with idiomatic
references. Separate source and API friction from diagnostics and measured
edit–run cost; fix the demonstrated obstacle, not a test count.

Name the exact source route and observable success, rejection and cleanup behavior.
Identify missing syntax, library and checker dependencies before selecting a slice.
A smaller real caller may qualify its route without qualifying the larger specimen.
If an observable contract is ambiguous or conflicts with a required program, resolve
it at its owner using [language-contracts](../language-contracts/SKILL.md). Follow the
authorized sequencing: a scoped ambiguity need not block independent accepted work,
but a design-only phase does not authorize starting deferred implementation.

## Preserve modular checking and actual state

- Resolve semantics in one checked program before emission. Do not recheck generic
  source for each specialization, grant private-body privileges, reconstruct
  semantics from source text or provide partial execution fallbacks.
- Check generic definitions against public interfaces. Preserve actual owners,
  backing loans, initialization, protected outgoing payloads and cleanup/cancellation
  lifecycles. Do not fabricate ownership or mask missing proof with blanket Copy,
  static or borrow-free restrictions, implicit cloning, boxing or allocation.
- Trace a precision failure to the contract, API or checker representation before
  changing semantics. Refactor the affected machinery when its abstraction is
  inadequate; remove superseded proof paths after their responsibilities migrate.
- Respect the [runtime representation boundary](../../../docs/backend.md#internal-runtime-boundary)
  until an explicit, contracted and measured replacement; it is not a permanent
  source-language restriction.
- Migrate checking, lowering, diagnostics, standard APIs, callers and the current
  reference coherently. Source migration is semantic, not token replacement.
  Do not add compatibility modes or aliases for retired interfaces; keep
  intermediate commits honest and runnable.

## Qualify the delivered route

Follow [required commands](../../../docs/conformance.md#required-commands) for the
affected route, including real CLI paths and the separately checked embedded runtime.
That document owns exact tools, commands and documentation-only gates.

- Add or update tests for named risks, not quotas. Intended negatives are checker-only
  and must reject for the intended operation/reason, not unsupported syntax.
  Never native-execute unsafe or intended-rejection programs.
- Exercise real entry points when helper tests miss the risk. Preserve distinct
  integrity, recovery, concurrency and compatibility protection; reuse valid evidence.
- Update [language](../../../docs/language.md) for actual support,
  [roadmap](../../../docs/roadmap.md) for remaining dependencies and
  [conformance](../../../docs/conformance.md) for exact source/route evidence.
  Update the affected [comparison row](../../../comparisons/README.md#compare-by-workload)
  when it describes a route the slice changed. At milestone close, state what
  is now runnable, what competitive gap remains, and the next discriminating
  check. Witnesses specify expected outcomes; they are not evidence of execution.
- Report unrun tools/platforms and retain historical gaps. Do not weaken assertions
  to qualify translated targets or advance platform checkpoints through prose.
