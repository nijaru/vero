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

Name the exact source route and observable success, rejection and cleanup behavior.
Identify missing syntax, library and checker dependencies before selecting a slice.
A smaller real caller may qualify its route without qualifying the larger specimen.
If an observable contract is ambiguous or conflicts with a required program, resolve
it at its owner using [language-contracts](../language-contracts/SKILL.md); continue
independent accepted work rather than impose a project-wide design gate.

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
- The current opaque-runtime/scalar boundary is an implementation constraint until
  an explicit, measured replacement, not a permanent source-language restriction.
- Migrate checking, lowering, diagnostics, standard APIs, callers and the current
  reference coherently. Source migration is semantic, not token replacement.
  Do not add compatibility modes or aliases for retired interfaces; keep
  intermediate commits honest and runnable.

## Qualify the delivered route

Follow [required commands](../../../docs/conformance.md#required-commands), including
debug and release semantic/native tests and affected real CLI paths. Embedded
`src/runtime.rs` needs the separate rustfmt and clippy-driver checks plus the
allocator/I/O launcher; workspace checks do not substitute for them.

- Add or update tests for named risks, not quotas. Intended negatives are checker-only
  and must reject for the intended operation/reason, not unsupported syntax.
  Never native-execute unsafe or intended-rejection programs.
- Exercise real entry points when helper tests miss the risk. Preserve distinct
  integrity, recovery, concurrency and compatibility protection; reuse valid evidence.
- Update [language](../../../docs/language.md) for actual support,
  [roadmap](../../../docs/roadmap.md) for remaining dependencies and
  [conformance](../../../docs/conformance.md) for exact source/route evidence.
  Witnesses specify expected outcomes; they are not evidence of execution.
- Report unrun tools/platforms and retain historical gaps. Do not weaken assertions
  to qualify translated targets or advance platform checkpoints through prose.
