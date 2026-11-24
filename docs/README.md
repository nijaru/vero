# Documentation

The accepted language and the partially migrated compiler are different subjects.
Choose a route below; research, reviewer reports and historical commits do not
override the maintained contracts. A design example is not a support claim.

## Start with the reader's task

### Develop or review the language contract

1. Start from the [goals](constitution.md#decision-priorities) and a
   [complete user workflow](#contract-topics-and-combined-programs), including how
   that program will grow or be refactored.
2. Read the full affected [core contracts](core-design.md), their
   [invariants versus chosen policies](core-design.md#0-semantic-invariants-and-design-choices)
   and the connected program outcomes.
3. Use the [reference map](../comparisons/README.md#select-reference-models) and
   [comparative evidence](../comparisons/contracts.md) to compare coherent alternatives.
4. Use the [review sequence](roadmap.md#language-design-review) for a whole-language
   pass, or [open evaluations](roadmap.md#open-design-evaluations) for an unsettled
   question. Neither is a second semantic specification.

The [language-contracts skill](../.agents/skills/language-contracts/SKILL.md) owns agent
review procedure, including input pinning, verifying findings and closing decisions.
Research and reviews are evidence, not automatic amendments to the accepted contract.

### Implement or qualify an accepted contract

1. Establish the intended behavior from the affected core contract and witnesses.
2. Read [current support and gaps](language.md) and the
   [dependency/qualification focus](roadmap.md#readiness-and-qualification-focus).
3. Use [checker navigation](compiler-semantics.md#navigation) to load the affected
   subsystem, or the [native boundary](backend.md#one-checked-input), then inspect
   its source. Existing representation is not a source-language
   constraint to preserve.
4. Follow [required verification](conformance.md#required-commands). Update actual
   support and source-specific evidence only for the route delivered.

The [compiler-implementation skill](../.agents/skills/compiler-implementation/SKILL.md)
owns agent delivery procedure. Follow the authorized design/implementation sequencing;
a slice migrates checking, native lowering, diagnostics, standard APIs, callers and
the implemented reference together.

### Run, learn or look up supported behavior

Start with [install and run](../README.md#install-and-run),
[standalone basics](../examples/README.md#start-small) and the
[ownership walkthrough](learn.md). The [example guide](../examples/README.md)
includes borrowed resources/retry, collections of checked-out buffers and shared
views, writer cleanup, and the records parser/query workload.

The [language reference](language.md) owns exact current rules, including
[types/acquisition](language.md#types-and-access),
[receiver adjustment](language.md#inherent-methods),
[references/origins](language.md#references-and-function-origins), and
[cleanup/execution limits](language.md#cleanup-and-execution-limits).
Walkthroughs explain that subset; they are not another capability inventory.

## Maintained owners

| Question | Owner | Status |
|---|---|---|
| What should Vero optimize for? | [Constitution](constitution.md) | Accepted priorities and constraints |
| How should I name things and design consistent APIs? | [Naming and API conventions](api-style.md) | Style and API review guidance, not language rules |
| What does the intended language mean? | [Core design](core-design.md) | Accepted source contract with CPU-first delivery, revisable through explicit reconciliation |
| Which interactions must hold or reject? | [Design witnesses](design-witnesses.md) | Standalone controls and cross-program obligations, not a second definition of language rules |
| What must a complete design program do? | Linked [specimen source and guides](#contract-topics-and-combined-programs) | Exact program outcomes, traces and mutations; witnesses link here rather than copying them |
| What do other models establish? | [Comparison map](../comparisons/README.md), [contract review](../comparisons/contracts.md), per-project pages | Source/evidence boundaries, findings, versions and route limits; not adopted Vero decisions |
| Which choices remain under evaluation? | [Roadmap open evaluations](roadmap.md#open-design-evaluations) | Unchosen alternatives and discriminating questions |
| Which implementation dependencies come next? | [Roadmap](roadmap.md) | Sequencing of dependency-closed slices, not a second support inventory |
| What works in the compiler today? | [Language reference](language.md) | Partially migrated implementation and gaps |
| How does the current compiler work? | [Compiler architecture](compiler-semantics.md) | Existing checker/IR machinery |
| How is native code built? | [Backend](backend.md) | Existing tooling, internal ABI and runtime/target limits |
| What has actually been verified? | [Conformance](conformance.md) | Required commands, exact source/route checkpoints and historical gaps |
| How do I run examples? | [Example guide](../examples/README.md) | Current source, commands and output/error behavior |

## Contract topics and combined programs

The specimens below exercise the **accepted design**, often beyond current compiler
support. They cooperate within one declared docs/specimens source root; their entry
module directories and the process working directory are not dependency boundaries.
External roots use the [explicit export boundary](core-design.md#declarations-modules-and-lookup). Their guides own exact expected outcomes and composition mutations; the
witness catalog connects them to standalone accept/reject controls. Neither reading
nor editing them establishes execution. Use the language reference for support and
conformance for qualification.

| Topic | Contract and complete program |
|---|---|
| Inference and visible interfaces | [Declaration-scoped applications](core-design.md#declaration-scoped-applications), [checked-interface inspection](core-design.md#checked-interface-inspection), [stable API artifacts/build inputs](core-design.md#stable-interface-artifacts-and-build-inputs), and [numeric inference views](specimens/numeric-report/README.md#contextual-error-cases-and-visible-inference); the inspect command is planned, not implemented |
| Everyday application | [Bounded file input](core-design.md#bounded-filesystem-input) and [printing/presentation](core-design.md#ordinary-printing-and-text-presentation) through the [complete report application](specimens/numeric-report/application/README.md), including recoverable output; not current compiler execution |
| Helper extraction and ordinary authoring | [Numeric/layout authoring witnesses](design-witnesses.md#numeric-layout-and-authoring-checks) and [cohesive refactors](design-witnesses.md#cohesive-surface-refactors) |
| References and input preparation | [Value identity, target bindings and bounded known-reference views](core-design.md#reference-inspection), [iterator caller](specimens/stdlib/iteration/lib.vro), and [negative controls](design-witnesses.md#reference-inspection-controls) |
| Fixed-buffer systems code | [Page parser](specimens/fixed-page/README.md): endian decoding, checked bounds, borrowed results and reuse without heap storage or host I/O |
| Borrowed-buffer processing | [Streaming pipeline](specimens/streaming-pipeline/README.md): refusal, retained-item retry, cleanup and completion |
| Collection ownership | [Row store](specimens/row-store/README.md): retained mutable elements, owned remainders, optional initialized slots and fallible arrays |
| Shared mutable identity | [Checked interior storage](core-design.md#checked-interior-storage), [complete shared registry](specimens/stdlib/README.md#shared-registry-and-actual-owner-recovery) and [guard rejection controls](design-witnesses.md#checked-interior-storage); explicit runtime borrow refusal, not concurrent payload permission |
| Text/byte boundaries | [UTF-8 document/report](specimens/text-records/README.md): actual-owner refusal, temporary keys, generated-output reuse, edits, publication and bounded indexing |
| Numeric composition | [Decimal report](specimens/numeric-report/README.md): parsing/totals, generic errors, affine operators, named/piped preparation, sizes and resumable output |
| Generic algorithms and lending | [Ordinary sort and search](specimens/stdlib/README.md#start-with-ordinary-sort-and-search), then generic affine records, adapters, lending selection, integer boundaries and failure cleanup |
| Callable values and defaults | [Configured reporting and retained work](specimens/numeric-report/application/README.md#loading-computation-and-output-are-separate-operations), [stored policies](specimens/numeric-report/application/README.md#stored-policy-composition), [declaration-owned defaults](core-design.md#value-defaults-and-call-shape-contracts), [typed packs](core-design.md#typed-packs), [generic interfaces](specimens/numeric-report/application/interfaces.vro), [public applied result families](core-design.md#public-invocation-results) with [stored producer results](specimens/numeric-report/application/results.vro) and [producer-owned caches](specimens/numeric-report/application/cache.vro), and [closure programs](specimens/closures/README.md) for capture, lending and factory relationships |
| Error composition | [Typed loading and owned recovery](specimens/error-composition/README.md): explicit wrapping, lexical handlers, infallible extraction and retry with actual state |
| Runtime-selected handlers | [Synchronous event service](specimens/event-service/README.md): fixed-capacity admission, fresh event borrows, actual-owner removal and a separate application assembly boundary |
| Cleanup and external completion | [Completion contract](core-design.md#8-cleanup-and-fallible-completion) and streaming/closure programs; failed-operand cleanup precedes recovery, while successful catch preserves propagation's expression region |
| CPU, GPU and tensor-accelerator compatibility | [Hardware authoring goal](constitution.md#source-and-abstraction), [open target contracts](roadmap.md#ordinary-code-gpu-authoring) and [parallel/device boundaries](design-witnesses.md#parallel-and-device-boundary-compatibility); no accelerator backend is selected or qualified |
| Storage and optimization | [Effects/hosted storage](core-design.md#optimization-effects-and-hosted-storage) and [comparative review](../comparisons/contracts.md#storage-staging-and-optimization-review): source ownership versus allocation, destruction, persistence and static computation |

Reconcile an adopted correction at these owners rather than appending contradictory
plans or creating a second specification. Keep contracts, usage, reproducible
evidence and necessary rationale self-contained here; personal workflow, session
state and private research are not prerequisites for reviewing the language.
