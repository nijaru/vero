# Documentation

The accepted language and the partially migrated compiler are different subjects.
Choose a route below; research, reviewer reports and historical commits do not
override the maintained contracts. A design example is not a support claim.

## Start with the reader's task

### Develop or review the language contract

1. Start from the [goals](constitution.md#decision-priorities) and a
   [complete user workflow](#contract-topics-and-combined-programs), including how
   that program will grow or be refactored.
2. Read the modular [language specification](spec/README.md), its
   [semantic invariants](spec/README.md#semantic-invariants), and the affected chapters.
3. Use the [reference map](../comparisons/README.md#select-reference-models) and
   [workload comparisons](../comparisons/README.md#compare-by-workload) to find
   an idiomatic upstream example or a matched local program. Use the
   [comparative findings](../comparisons/contracts.md) to compare alternatives.
4. Use the [review sequence](roadmap.md#language-design-review) for a whole-language
   pass, or [open evaluations](roadmap.md#open-design-evaluations) for an unsettled
   question. Neither is a second semantic specification.

The [language-contracts skill](../.agents/skills/language-contracts/SKILL.md) owns agent
review procedure, including input pinning, verifying findings and closing decisions.

### Implement or qualify an accepted contract

1. Establish the intended behavior from the affected chapter under [docs/spec/](spec/README.md) and witnesses.
2. Read [current support and gaps](language.md) and the
   [dependency/qualification focus](roadmap.md#readiness-and-qualification-focus).
3. Use [checker navigation](compiler-semantics.md#navigation) to load the affected
   subsystem, or the [native boundary](backend.md#one-checked-input), then inspect
   its source. Existing representation is not a source-language constraint to preserve.
4. Follow [required verification](conformance.md#required-commands). Update actual
   support and source-specific evidence only for the route delivered.

The [compiler-implementation skill](../.agents/skills/compiler-implementation/SKILL.md)
owns agent delivery procedure.

### Run, learn or look up supported behavior

Start with [install and run](../README.md#install-and-run),
[standalone basics](../examples/README.md#start-small) and the
[ownership walkthrough](learn.md). The [example guide](../examples/README.md)
includes borrowed resources/retry, collections, and writer cleanup. For larger
runnable programs, try the [records index](../examples/README.md#records-parser-and-queries),
[report and delivery tests](../examples/text-records/README.md), or
[streaming P5 inspector](../examples/pgm-inspect/README.md#read-p5-in-chunks).
Use [conformance](conformance.md#coverage-and-evidence-navigation) to see what
was exercised, including which error paths and refactors were checked.

The [language reference](language.md) owns exact current rules, including
[types/acquisition](language.md#types-and-access),
[receiver adjustment](language.md#inherent-methods),
[references/origins](language.md#references-and-function-origins), and
[cleanup/execution limits](language.md#cleanup-and-execution-limits).

## Maintained owners

| Question | Owner | Status |
|---|---|---|
| What should Vero optimize for? | [Constitution](constitution.md) | Accepted priorities and constraints |
| How should I name things and design consistent APIs? | [Naming and API conventions](api-style.md) | Style and API review guidance, not language rules |
| What does the intended language mean? | [Language specification](spec/README.md) ([hub](core-design.md)) | Accepted modular contract, revisable through explicit reconciliation |
| Which interactions must hold or reject? | [Design witnesses](design-witnesses.md) | Standalone controls and cross-program obligations |
| What must a complete design program do? | Linked [specimen source and guides](#contract-topics-and-combined-programs) | Exact program outcomes, traces and mutations |
| What do other models establish? | [Comparison map](../comparisons/README.md), [contract review](../comparisons/contracts.md) | Source/evidence boundaries, findings, versions and route limits |
| Which choices remain under evaluation? | [Roadmap open evaluations](roadmap.md#open-design-evaluations) | Unchosen alternatives and discriminating questions |
| Which implementation dependencies come next? | [Roadmap](roadmap.md) | Sequencing of dependency-closed slices |
| What works in the compiler today? | [Language reference](language.md) | Partially migrated implementation and gaps |
| How does the current compiler work? | [Compiler architecture](compiler-semantics.md) | Existing checker/IR machinery |
| How is native code built? | [Backend](backend.md) | Existing tooling, internal ABI and runtime/target limits |
| What has actually been verified? | [Conformance](conformance.md) | Required commands, exact source/route checkpoints and gaps |
| How do I run examples? | [Example guide](../examples/README.md) | Current source, commands and output/error behavior |

## Contract topics and combined programs

The specimens below exercise the **accepted design**, often beyond current compiler
support. They cooperate within one declared `docs/specimens` source root; external
roots use the [explicit export boundary](spec/01-syntax-and-modules.md#modules-imports-and-visibility).
Neither reading nor editing them establishes execution. Use [language.md](language.md)
for support and [conformance.md](conformance.md) for qualification.

| Topic | Contract and complete program |
|---|---|
| Inference and visible interfaces | [Generics and defaults](spec/05-generics-and-traits.md), [checked-interface inspection](spec/09-representation-and-tooling.md#checked-interface-inspection-vero-inspect), and [numeric inference views](specimens/numeric-report/README.md#contextual-error-cases-and-visible-inference) |
| Everyday application | [I/O and formatting](spec/07-numerics-and-text.md#io-and-formatting) through the [complete report application](specimens/numeric-report/application/README.md), including recoverable output |
| References, reborrowing, and disjoint regions | [Unified references, call-site reborrowing, and named regions](spec/02-ownership-and-borrowing.md), [streaming pipeline](specimens/streaming-pipeline/README.md), and [iterator caller](specimens/stdlib/iteration/lib.vro) |
| Fixed-buffer systems code | [Page parser](specimens/fixed-page/README.md): endian decoding, checked bounds, borrowed results and reuse without heap storage or host I/O |
| Incremental parsing and EOF | [P5 statistics in chunks](specimens/incremental-pgm/README.md): distinguish an incomplete input, a complete image, and a closed source without keeping a refill-buffer loan |
| Borrowed-buffer processing and cleanup | [Streaming pipeline](specimens/streaming-pipeline/README.md) and [non-publishing Drop / explicit release](spec/04-control-and-errors.md#cleanup-non-publishing-drop-and-explicit-completion) |
| Collection ownership and allocation policy | [Data and allocation policy](spec/03-data-and-containers.md) and [row store](specimens/row-store/README.md): hosted conveniences vs. owner-preserving `try_*` |
| Shared mutable identity | [Single-threaded shared storage](spec/03-data-and-containers.md#single-threaded-shared-ownership-and-interior-mutability) and [shared registry](specimens/stdlib/README.md#shared-registry-and-actual-owner-recovery) |
| Text/byte boundaries | [Bytes and validated UTF-8 text](spec/07-numerics-and-text.md#bytes-and-validated-utf-8-text) and [UTF-8 document/report](specimens/text-records/README.md) |
| Numeric composition | [Defined numerics](spec/07-numerics-and-text.md#defined-numerics) and [decimal report](specimens/numeric-report/README.md) |
| Generic algorithms, lending, and derives | [Generics, traits, and closed derives](spec/05-generics-and-traits.md) and [ordinary sort, search, and lending](specimens/stdlib/README.md#start-with-ordinary-sort-and-search) |
| Callables, opacity, and dynamic dispatch | [Callables, `opaque`, and `dyn Trait`](spec/06-callables-and-erasure.md), [erased policy cache](specimens/numeric-report/application/cache.vro), [closure programs](specimens/closures/README.md), and [event service](specimens/event-service/README.md) |
| Error composition | [Result-first error handling](spec/04-control-and-errors.md#result-first-error-handling) and [typed loading and owned recovery](specimens/error-composition/README.md) |
| Concurrency and CPU/GPU/TPU compute | [Concurrency and unified compute](spec/08-concurrency-and-compute.md) and [parallel compute specimen](specimens/parallel-compute/README.md) |
| Storage, optimization, and tooling | [Checked representation and optimization](spec/09-representation-and-tooling.md) and [comparative review](../comparisons/contracts.md#storage-staging-and-optimization-review) |

Reconcile an adopted correction at these owners rather than appending contradictory
plans or creating a second specification.
