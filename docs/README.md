# Vero documentation

The Clean-Slate Vero language design and all four cross-module soundness gates
are signed off. Start with the specification to
learn the language, then follow a specimen to see the contracts interact
across calls, cleanup, and execution boundaries.

## Document owners

| Question | Owner |
|---|---|
| What should Vero optimize for? | [Constitution](constitution.md) |
| What does a Clean-Slate program mean? | [Language specification](spec/README.md) and [semantic invariants](spec/README.md#semantic-invariants) |
| What do standard APIs promise about behavior and cost? | [Standard library](stdlib.md) |
| What small edits distinguish acceptance from rejection? | [Design witnesses](design-witnesses.md) |
| Which design questions and delivery dependencies remain? | [Roadmap](roadmap.md) |
| Which claims have cross-language evidence? | [Comparison guide](../comparisons/README.md) and [contract analysis](../comparisons/contracts.md) |

## Contract topics and combined programs

The seven specimens exercise the selected design in complete callers. Each
README is the entry point for the program and its expected behavior.

| Specimen | Start here for |
|---|---|
| [Fixed-page parser](specimens/fixed-page/README.md) | Bounds, validation, typed errors, and views backed by caller storage. |
| [Log aggregator](specimens/log-aggregator/README.md) | Scoped file tallies, refused batch growth, and projected entry updates. |
| [Request arena](specimens/request-arena/README.md) | Request-local allocation, cleanup, and the lifetime of arena-backed values. |
| [Streaming processor](specimens/streaming-processor/README.md) | Refillable search, concurrent regional access, and interrupted output. |
| [Physics table](specimens/physics-table/README.md) | Struct-of-arrays storage and checked disjoint access to simulation data. |
| [GPU transpose](specimens/gpu-transpose/README.md) | Tiled workgroup computation, uniformity, and host completion. |
| [KV server](specimens/kv-server/README.md) | Package boundaries, erased storage, channels, deadlines, and C interop. |

For a narrow corner case, start with the [accept/reject controls](design-witnesses.md).
For a review that crosses seams in the design, use the
[four gates](roadmap.md#language-design-review) and trace the relevant code and
contracts together.

## Change or review a contract

Put language changes in `spec/` and library promises in `stdlib.md`. Update
any affected witnesses and specimens with the expected behavior on success,
refusal, and ordinary early exit. Include a realistic edit such as extracting
a helper, forwarding a view, or changing the order of cleanup.

The [language-contracts skill](../.agents/skills/language-contracts/SKILL.md)
sets out the review procedure. The [open evaluations](roadmap.md#open-design-evaluations)
record alternatives still under consideration. Run `python3 tests/check_docs.py`
after updating cross-references.

## V1 prototype status

The existing compiler and runnable examples belong to the paused V1
prototype. These guides describe its supported routes and historical execution
evidence. Clean-Slate qualification is ahead.

| Question | V1 prototype document |
|---|---|
| What source does the compiler accept? | [Implemented language subset](language.md) |
| How does the checker represent an accepted program? | [Compiler semantics](compiler-semantics.md) |
| How does the compiler lower to native code? | [Native backend](backend.md) |
| Which source, toolchain, and execution routes were verified? | [Conformance](conformance.md) |

To run the prototype, see [install and run](../README.md#install-and-run), the
[ownership walkthrough](learn.md), and the [example guide](../examples/README.md).

## Implementation and qualification

The project is moving into Clean-Slate compiler and tooling architecture
and implementation. The [roadmap](roadmap.md#clean-slate-vero-implementation-and-qualification)
tracks delivery and qualification. The
[representation and tooling chapter](spec/09-representation-and-tooling.md)
owns the checked program, command, diagnostic, and test runner contracts. Use the V1
[required commands](conformance.md#required-commands) when checking changes
that affect prototype routes.
