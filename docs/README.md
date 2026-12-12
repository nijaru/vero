# Vero documentation

Start with the [runnable examples](../examples/README.md). The specification
defines the language; the [roadmap](roadmap.md) describes what the compiler
supports and where work remains. Vero is unreleased and subject to change.

## Document owners

| Question | Owner |
|---|---|
| What should Vero optimize for? | [Constitution](constitution.md) |
| What does a program mean? | [Language specification](spec/README.md) and [semantic invariants](spec/README.md#semantic-invariants) |
| What do standard APIs promise about behavior and cost? | [Standard library](stdlib.md) |
| What small edits distinguish acceptance from rejection? | [Design witnesses](design-witnesses.md) |
| Which design questions and delivery dependencies remain? | [Roadmap](roadmap.md) |
| How do I get syntax highlighting and editor support? | [Editor setup](../editors/README.md) |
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

Check the [design limits](roadmap.md#baseline-exclusions) before adding a
feature. Use the [tooling commands](spec/09-representation-and-tooling.md#project-and-target-selection)
and [test guide](../tests/README.md) to verify compiler behavior. Run
`python3 tests/check_docs.py` after editing documentation.
