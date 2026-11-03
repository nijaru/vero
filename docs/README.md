# Documentation

The accepted language has been redesigned; the current compiler has not yet completed
that migration. Choose the owner for the question rather than treating every example
as currently executable. Research and old commits do not override these owners.

## Start with the reader's task

- **Run and learn:** [build and run](../README.md#build-and-run), then the
  [standalone basics](../examples/README.md#start-small),
  [ownership walkthrough](learn.md), [borrowed resources and retry](../examples/README.md#borrowed-resources-and-owned-recovery),
  [collections of checked-out buffers](../examples/README.md#checked-out-buffers-in-a-collection),
  [leases of shared views](../examples/README.md#leases-of-shared-buffer-views),
  [collection writer cleanup](../examples/README.md#borrowed-writers-in-a-collection),
  and [records program](../examples/README.md#records-parser-and-queries).
- **Look up a current rule:** [language reference](language.md). Use its topic links
  rather than assuming an accepted-design snippet is supported.
- **Choose an argument contract:** [types and acquisition](language.md#types-and-access)
  and [receiver adjustment](language.md#inherent-methods).
- **Return or retain a view:** [references and origins](language.md#references-and-function-origins).
  Check the difference between descriptor-slot children and whole displacement.
- **Review what inference means:** the [chosen checked-interface view](core-design.md#checked-interface-inspection)
  exposes resolved contracts without body privileges. The inspect command is not
  implemented yet; the [numeric example](specimens/numeric-report/README.md#contextual-error-cases-and-visible-inference)
  specifies its required output. [Generic application rules](core-design.md#declaration-scoped-applications)
  distinguish local inference/fallback from fixed named interfaces.
- **Extract a helper or debug borrowing:** [authoring witnesses](design-witnesses.md#numeric-layout-and-authoring-checks)
  describe required behavior; the language reference describes today's limits.
- **Understand cleanup and failures:** [current cleanup](language.md#cleanup-and-execution-limits)
  and the [accepted completion contract](core-design.md#8-cleanup-and-fallible-completion).
- **Stress the chosen borrowing model:** [borrowed-buffer pipeline](specimens/streaming-pipeline/README.md)
  contains design-only library/driver source and refactoring/failure mutations, not
  compiler support or execution evidence.
- **Stress collection ownership:** [row-store source](specimens/row-store/README.md)
  combines retained mutable elements, owned remainders, initialized optional slots,
  and fallible array construction. It is design-only, not compiler support.
- **Stress text and byte boundaries:** [UTF-8 document/report source](specimens/text-records/README.md)
  combines owner-preserving rejection, temporary lookup keys, byte-coordinate edits,
  explicit text publication and a bounded stable metadata index. It is design-only,
  not compiler support.
- **Stress numeric composition:** [decimal report source](specimens/numeric-report/README.md)
  combines checked parsing/totals, generic failure ownership, affine operator outputs,
  named/piped call preparation, explicit size conversions and resumable byte output.
  It is design-only, not compiler support.
- **Design reference-heavy APIs:** [bounded reference inspection](core-design.md#reference-inspection)
  keeps known shared/scalar use separate from reference transport. The
  [iterator caller](specimens/stdlib/iteration.vro) and
  [negative controls](design-witnesses.md#reference-inspection-controls) are
  design-only; the [current reference](language.md#types-and-access) owns support.
- **Audit standard-library algorithms:** [slice search/sort, iterator adapters and lending selection](specimens/stdlib/README.md)
  provide complete generic bodies, integer boundaries, and affine borrowed-record
  callers with comparison failure and cleanup. They are design-only, not compiler support.
- **Stress closure APIs:** [local, returned, stateful, consuming and lending callbacks](specimens/closures/README.md)
  combine ordinary callable ownership, trait factory outputs and result relationships. This is design-only,
  not compiler support.
- **Stress error composition:** [typed loading and owned recovery](specimens/error-composition/README.md)
  combines explicit error wrapping, lexical recovery, infallible extraction and retry
  with actual input/state. Handler heads use ordinary match cleanup, not try's region. This is design-only, not compiler support.
- **Compare language alternatives:** the [reference map](../comparisons/README.md#select-reference-models)
  connects complete programs, focused kernels and source/documentation-only models,
  including storage and GPU alternatives. [Contract review](../comparisons/contracts.md)
  owns findings from the executable corpus and its limits. Compare the relevant
  implementations and refactorings, not just surface examples or whether another
  language reproduces Vero's choices; external execution does not establish Vero
  pipeline support or a performance ranking.
- **Review storage and optimization:** [effects and hosted storage](core-design.md#optimization-effects-and-hosted-storage)
  distinguish physical allocation from source ownership, failure and cleanup. The
  [comparative review](../comparisons/contracts.md#storage-staging-and-optimization-review)
  examines persistent data and static computation without adopting a managed-data default
  or const-function syntax.
- **Evaluate a design change:** start with the [goals and trade-offs](constitution.md#decision-priorities),
  the [semantic invariants versus chosen policies](core-design.md#0-semantic-invariants-and-design-choices),
  the affected core contract, and a complete program or refactor
  whose expected behavior is independently specified. Compare syntax, semantics,
  source complexity, runtime costs, and compiler costs together. A current rejection
  may expose a checker limit rather than a language-design failure.
- **Choose an implementation slice:** start with the [readiness and qualification focus](roadmap.md#readiness-and-qualification-focus)
  with the current reference and conformance evidence. Establish the required source
  behavior before choosing checker machinery; architecture describes the current
  implementation, not requirements to preserve.

The walkthrough teaches supported behavior, the reference owns its exact rules,
and the design owns intended meaning. None is a second capability inventory.

## Maintained owners

| Question | Owner | Status |
|---|---|---|
| What should Vero optimize for? | [Constitution](constitution.md) | Accepted priorities and constraints |
| What does the intended language mean? | [Core design](core-design.md) | Chosen scoped CPU language, including breaking contracts |
| Which interactions must that design support? | [Design witnesses](design-witnesses.md) | Expected behavior, not execution evidence |
| What works in the compiler today? | [Language reference](language.md) | Partially migrated implementation and gaps |
| What should be reviewed or implemented next? | [Roadmap](roadmap.md) | Qualify existing programs through dependency-closed compiler slices; refine contracts for concrete problems |
| How does the current compiler work? | [Compiler architecture](compiler-semantics.md) | Existing checker/IR implementation, not future language requirements |
| How is native code built? | [Backend](backend.md) | Existing tooling, internal ABI, runtime/target limits |
| What has actually been verified? | [Conformance](conformance.md) | Required commands, exact source/route checkpoints, gaps |
| How do I run examples? | [Example guide](../examples/README.md) | Standalone basics and the records CPU workload; current source and output/error behavior |

The language reference owns compiler support and remaining gaps. Internal checker
authority machinery is not another source-level protocol or a compatibility
commitment. Core-design examples may use still-unimplemented facilities;
README/records and walkthrough examples target the current compiler.

A migration slice updates source checking, complete native lowering, diagnostics,
callers, and the implemented reference together. Passing an earlier subset or reading
an accepted witness does not establish new support. Conformance alone owns platform
claims. Changes to an accepted contract need explicit reconciliation, not an alternative
private specification or an appended contradictory plan.

Repository documentation serves language users, reviewers, and implementers. Keep
contracts, usage, reproducible evidence, and rationale needed to understand a
trade-off here. Personal workflow, session state, and private research are not
prerequisites for understanding or contributing to the design.
