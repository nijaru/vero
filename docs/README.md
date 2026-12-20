# Vero documentation

[Install Vero](../README.md#install-and-run) and start with
[Learn Vero](guide/README.md). For working code, browse the
[single-file examples](../examples/README.md) or follow a posting through
[Ledger](../examples/ledger/README.md). Vero is unreleased.
The specification defines what programs mean; the
[roadmap](roadmap.md#implementation-and-qualification) records which features
and targets have been tested.

For the redesign, start with the [design overview](design/README.md)
and [active sprint](roadmap.md#active-sprint--days). The
[Design 11 reference](design/next.md) describes the adopted target,
not a claim of current compiler support.

## Document owners

| Question | Owner |
|---|---|
| Who is Vero for, and what should it optimize for? | [Product strategy](constitution.md#product-strategy) and [constitution](constitution.md) |
| What design are we building toward? | [Design 11](design/next.md) |
| What choices are being explored? | [Design studies](design/README.md#review-a-choice) |
| Why does today's language work this way? | [Current model](current-model.md) |
| What does a program mean? | [Language specification](spec/README.md) and [semantic invariants](spec/README.md#semantic-invariants) |
| What do standard APIs promise about behavior and cost? | [Standard library](stdlib.md) |
| What small edits distinguish acceptance from rejection? | [Design witnesses](design-witnesses.md) |
| What should keep working across updates? | [Compatibility and migration](roadmap.md#compatibility) |
| What work remains? | [Engineering roadmap](roadmap.md#current-priorities), [language simplification](roadmap.md#language-simplification--weeks) and [active sprint](roadmap.md#active-sprint--days) |
| How do I check, run, test or inspect a package? | [CLI commands](spec/09-representation-and-tooling.md#project-and-target-selection) |
| How do I get syntax highlighting and editor support? | [Editor setup](../editors/README.md) |
| What happened when we changed a real program? | [Application and compiler evidence](qualification.md) |
| How do other languages handle the same workloads? | [Cross-language design comparisons](comparisons.md) |

## Complete programs

The [specimen guide](specimens/README.md) explains how to run these programs.
Each README describes the expected results and edits the checker should reject.

| Specimen | Start here for |
|---|---|
| [Fixed-page parser](specimens/fixed-page/README.md) | Bounds, validation, typed errors, and views backed by caller storage. |
| [Log aggregator](specimens/log-aggregator/README.md) | Scoped file tallies, fallible insertion, and projected entry updates. |
| [Request arena](specimens/request-arena/README.md) | Arena reset, cleanup and repeatable graph traversal with pool IDs. |
| [Streaming processor](specimens/streaming-processor/README.md) | Refillable search, concurrent regional access, and interrupted output. |
| [Physics table](specimens/physics-table/README.md) | Struct-of-arrays storage and checked disjoint access to simulation data. |
| [GPU transpose](specimens/gpu-transpose/README.md) | Tiled workgroup computation, uniformity, and host completion. |
| [KV server](specimens/kv-server/README.md) | Borrowed key lookup, erased storage, channels, deadlines and C interop. |

## Change or review a contract

Use the [four cross-module cases](roadmap.md#language-design-review) to
check whether a caller can predict ownership, failure and cleanup from
the public interface alone.

Keep proposals in `design/`. Put adopted language changes in `spec/` and
library promises in `stdlib.md`. Update
any affected witnesses and specimens with the expected behavior on success,
refusal, and ordinary early exit. Include a realistic edit such as extracting
a helper, forwarding a view, or changing the order of cleanup.

Check the [design limits](roadmap.md#baseline-exclusions) before adding a
feature. Follow the [test guide](../tests/README.md#verify-a-checkout) to
verify compiler behavior, links and [executable examples](../tests/README.md#executable-documentation).
