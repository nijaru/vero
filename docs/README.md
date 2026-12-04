# Vero documentation

Vero is finalizing the V2 language design. The specification and library
reference define the selected contracts. The compiler and runnable examples
document the V1 prototype, whose implementation is paused while V2 design
finalizes.

## Document owners

| Question | Owner |
|---|---|
| What should Vero optimize for? | [Constitution](constitution.md) |
| What does a V2 program mean? | [V2 language specification](spec/README.md) and its [semantic invariants](spec/README.md#semantic-invariants) |
| How are standard APIs named, and what behavior and cost do they promise? | [V2 standard library](stdlib.md), including [naming and API conventions](stdlib.md#naming-and-api-conventions) |
| Which small changes distinguish acceptance, rejection, or observable effects? | [Design witnesses](design-witnesses.md) |
| How do the contracts compose across an entire program? | [V2 specimens](specimens/) and the program guides below |
| Which decisions are open, and in what order will V2 be delivered? | [Roadmap](roadmap.md) |
| What do other languages and matched workloads establish? | [Comparison map](../comparisons/README.md) and [comparative findings](../comparisons/contracts.md) |

## Develop or review the V2 design

Start with the constitution, the relevant specification chapters, and the
nearest complete program. Exercise a realistic refactor or failure path.
Use a witness when a small change distinguishes two interpretations of the
contract. Use [open evaluations](roadmap.md#open-design-evaluations) to find
questions whose alternatives are still under consideration.

Put changes to language rules in the specification and changes to library
behavior in the library reference. Update the affected programs and controls
with the decision. The [language-contracts skill](../.agents/skills/language-contracts/SKILL.md)
describes the review procedure.

## Contract topics and combined programs

These V2 specimens share a source root under `docs/specimens/`. Each guide
describes its program and the intended outcomes, including failure and cleanup
where relevant. They are design evidence. Compiler execution is recorded
separately in conformance.

| Program | Interaction to inspect |
|---|---|
| [Fixed-page parser](specimens/fixed-page/README.md) | Check endian fields and bounds, then borrow a result from caller storage. |
| [Incremental P5 parser](specimens/incremental-pgm/README.md) | Distinguish partial input, a completed image, and EOF across refills. |
| [Streaming pipeline](specimens/streaming-pipeline/README.md) | Reuse input storage, update separate state, and release leases explicitly. |
| [Row store](specimens/row-store/README.md) | Resume an owned continuation after collection refusal and retain mutable rows across cursor teardown. |
| [Standard library callers](specimens/stdlib/README.md) | Compose generic sort and search, lending, shared storage, and checked disjoint access. |
| [Error composition](specimens/error-composition/README.md) | Preserve typed errors, completed effects, and actual refused owners. |
| [Text records](specimens/text-records/README.md) | Validate bytes, retain borrowed records, and render a report. |
| [Numeric report](specimens/numeric-report/README.md) | Check numeric inference and defaults, then deliver output with recoverable errors. |
| [Closures](specimens/closures/README.md) and [event service](specimens/event-service/README.md) | Compare capture, opacity, and dynamic dispatch with borrowed results. |
| [Parallel compute](specimens/parallel-compute/README.md) | Follow placement, numerical policy, admission, and completion across CPU and accelerators. |

## V1 prototype status

**Paused while V2 design finalizes.** These documents describe the existing
compiler and its checkpoints.

| Question | V1 prototype document |
|---|---|
| What source does the compiler accept? | [Implemented language subset](language.md) |
| How does the checker represent the accepted program? | [Compiler architecture](compiler-semantics.md) |
| How does the compiler lower to native code? | [Native backend](backend.md) |
| Which commands and source-specific routes were verified? | [Conformance and execution evidence](conformance.md) |

For a runnable program, use [install and run](../README.md#install-and-run),
the [example guide](../examples/README.md), and the
[ownership walkthrough](learn.md).

## Implement or qualify an accepted contract

The [V2 implementation sequence](roadmap.md#future-v2-implementation-and-qualification)
starts after the design finalizes. Establish the contract and its witnesses
before choosing checker or lowering changes. The
[compiler-implementation skill](../.agents/skills/compiler-implementation/SKILL.md)
describes implementation and qualification procedure. Use the
[required commands](conformance.md#required-commands) for affected prototype routes
and record the exact source, target, and execution path qualified.
