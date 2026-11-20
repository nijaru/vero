# Roadmap

The [core design](core-design.md) is the accepted value/reference redesign.
The [language reference](language.md) describes the partially migrated compiler.
This roadmap separates completion of the chosen language from replacement of that
implementation. It does not preserve superseded semantics, declare draft features
delivered, or assign release dates.

## Design priority and implementation order

The accepted baseline is the implementation target, not a claim that the language
is fully validated or stable. Follow the [constitution's priority order](constitution.md#delivery-and-evidence):
improve the design where concrete programs expose problems; align and improve the
existing implementation next; add missing implementation parts as needed. Do not
polish behavior the chosen design replaces. A necessary new dependency may precede
improvement of an unrelated existing subsystem; this is not a blanket feature freeze.

Core records the selected contracts. Use the [example-led design review](#language-design-review)
to reconcile them as a cohesive language. Design and implementation can overlap:
settled areas can advance while examples or prototypes inform unsettled areas.
Keep current runnable examples truthful; candidate syntax and unsupported design
programs are not implementation claims. Disposable prototypes can answer a named
design question without becoming compiler features or permanent tests.

### Language-design review

Start with the [language goals](constitution.md#decision-priorities), then write or
reuse complete programs in candidate Vero syntax. Compare the same task and refactor
under credible alternatives before settling the rules it needs. Use the programs
to enumerate obligations, not the current compiler's feature list:

- **Ordinary hosted code:** load, summarize and deliver a report. Compare a loop
  with a [fold over the same data](specimens/numeric-report/application/README.md#loop-and-fold-over-the-same-report);
  keep the same failure priority, actual surviving owners and visible costs. Extract a policy or split a module without
  requiring private-body knowledge.
- **Systems control:** use the row store and streaming pipeline to preserve backing
  storage, return refused owners and retry only unfinished work. Add a fixed-buffer
  parser design probe when the existing examples cannot distinguish caller-supplied
  storage from a hidden hosted dependency. The [page parser](specimens/fixed-page/README.md)
  decodes a fixed-width header from a caller-owned page and return a borrowed payload or a precise error, without a
  heap or host I/O. Then separate byte decoding from page ownership across modules.
- **Later boundaries:** use a page or buffer handoff and a representative
  host/device operation to expose layout, transfer, synchronization and completion
  constraints. Specify what the core must preserve now; do not select an entire
  concurrency, foreign or accelerator API just to complete the CPU baseline.
- **Human and agent authoring:** use the same examples to judge whether a reader
  can predict costs and ownership, and make a common edit from the source and public
  interfaces. Boilerplate that agents can generate is still review cost.

For each obligation, decide whether it belongs in the core, in an ordinary library,
at a deferred boundary that constrains the core, or outside current goals. Keep
accepted meaning in Core, exact program outcomes with the specimens, and genuinely
open alternatives below. Use these connected review groups to check coverage:

| Decision group, in dependency order | Existing program and discriminating change | Contrasting reference models to consult |
|---|---|---|
| Value acquisition, reference access, origins, captures and cleanup ([Core 2–3](core-design.md#2-values-storage-and-copyability), [7–8](core-design.md#7-callables-and-closure-environments)) | [Closures](specimens/closures/README.md), [row store](specimens/row-store/README.md) and [pipeline](specimens/streaming-pipeline/README.md): helper extraction, added annotations, stored/returned callbacks and retained descriptors | Rust/Swift/Hylo access and capture, C++ shallow const and RAII, ATS/Pony ownership/capability alternatives |
| Data, containers, shared identity and text ([Core 4](core-design.md#4-nominal-data-and-ordinary-containers), [10](core-design.md#10-bytes-and-validated-text)) | [Text report](specimens/text-records/README.md): generated-text reuse, failed reload, small retained ranges and actual-owner recovery; row-store growth and interior guards | Swift COW, OCaml/Lean persistent values, Go shared storage, Rust/C++ affine containers, Zig allocators |
| Patterns, control, failures and completion ([Core 5](core-design.md#5-matching-destructuring-and-control-flow), [8](core-design.md#8-cleanup-and-fallible-completion), [11](core-design.md#11-errors-hosted-entry-and-io)) | [Loader](specimens/error-composition/README.md) and pipeline: add a failure after progress, retain a successful value, retry only completion and abandon a resource | OCaml/Haskell results and scopes, Koka/Effekt control, Go/Zig cleanup, Swift typed errors, Rust RAII |
| Generics, inference, traits, callable/default contracts and opaque families ([Core 6](core-design.md#6-generics-methods-and-requirements), [7](core-design.md#7-callables-and-closure-environments)) | [Report application](specimens/numeric-report/application/README.md) and [algorithms](specimens/stdlib/README.md): two helper layers, runtime policy selection, independently authored modules, stored producer results and lending | OCaml modules/functions, Rust/Swift traits and opacity, Go interfaces, C++ specialization, Mojo/Julia staging |
| Numerics, layout, indexing and static computation ([Core 9](core-design.md#9-numbers-and-bit-operations), [operator contracts](core-design.md#specialization-operators-and-interface-identity)) | [Numeric report](specimens/numeric-report/README.md): mixed widths, failure before commit, generic operators and a reused runtime/layout computation | Ada checked numerics, Zig comptime, Rust explicit widths, Julia promotion and specialization |
| Source organization, lookup and public interfaces ([Core 1](core-design.md#1-scope-and-source-conventions), [12](core-design.md#checked-interface-inspection)) | Split and rename the existing multi-module application; forward its API without changing identity, defaults or exposed guarantees | OCaml signatures, Go packages, Rust imports, Swift modules, Gleam aliases |
| External execution, operational restrictions and tool boundaries ([Core 12](core-design.md#12-checked-representation-and-validation), [later boundaries](#5-reconsider-excluded-extensions-only-at-their-boundaries)) | Existing boundary witnesses: empty work with effectful cleanup, retained foreign/task access, cancellation before quiescence and host/device helper reuse | Koka effects, Erlang/Pony transfer, Futhark/Slang capabilities, C/Swift foreign boundaries |

The baseline is ready for delivery when these programs and their changes have
predictable accept/reject behavior, ordered effects, ownership, cleanup and costs
under one set of rules; each included construct serves an identified program need;
and remaining questions are either explicit exclusions or matters to qualify through
implementation. Resolve cross-group conflicts at the semantic owner. A linked
example or passing docs check is not evidence of composition, and a reviewer
proposal is not an adopted rule.

The dependency paths below are for settled contracts, not a separate phase that
starts at a formal gate. Use implementation evidence to reopen a contract when it
exposes a concrete safety, usability or cost problem. For a representative program,
trace the source spelling, the public outcomes, and what checking and lowering
must preserve: names and types, owner and loan transitions, failure edges and
cleanup order. Sketch mechanisms only where they help explain or validate a rule;
choose neither source semantics by implementation accident nor internals by syntax alone.
The [design skill](../.agents/skills/language-contracts/SKILL.md) owns the review
method; [comparisons](../comparisons/README.md#select-reference-models) own evidence
navigation.

### Readiness and qualification focus

The corrected core contracts take precedence over older compiler behavior: migrate
call/pipe and immediate construction preparation together, guard-once selection with its retained
loans, uniform result-origin elision, and successful-catch expression regions with
failure-only checkpoint cleanup. The connected witnesses and specimens own exact
outcomes. Container conveniences compose existing split/exchange/extraction rules;
this design reconciliation itself advances no implementation or platform checkpoint.

Qualify constant parameter defaults with exact-item and full-arity calls. The
report's named stdout, explicit-writer and policy entry points must preserve
Write-only sinks, actual errors and refusal cleanup without runtime parameter-default
work. The design specimens do not establish implementation support.

The owned-fold and lending-collection programs already have chosen acquisition,
failure and cleanup policies. Their remaining unsupported forms are implementation
dependencies, not evidence that another collection API must be designed first.
The owned fold needs ordinary traits, associated types, callable values and loop
control; the lending variant additionally needs origin-indexed result families and
retained-candidate loans. The [row-step control](../tests/fixtures/result_recovery/row_step/main.vro)
packages an already-produced outcome generically. The [imported retry relay](../tests/fixtures/result_recovery/row_step/generic_retry.vro)
now produces the result through the indirect call, with whole owned inputs and
one active result family per arm. The [generic forwarding refactor](design-witnesses.md#fallible-collection-ownership)
exercises ownership-bearing success and refusal before adding the fold loop. Retain every input dependency the instantiated interface can carry
into that arm, and model cleanup of inputs not retained by the result. A result
with no caller-owned dependency is not necessarily absent: a concrete target can
construct a fresh owner. Check function-item adaptation against the same interface
before lowering; an invocation must not use a selected target's private proof.
In particular, [the concrete replacement control](../tests/fixtures/result_recovery/row_step/callback_replacement.vro)
shows that matching input/output types do not promise to return the same owner:
one target returns the input, and another destroys it and builds a replacement
borrowing from a separate argument. A model that unions only whole-T suppliers
would miss that second loan. Do not infer whole-owner transport from type equality
after specialization. Use the ordinary unrestricted interface first, not a new
annotation that excludes replacements. Revisit a more precise contract only if a
real caller needs a guarantee beyond ordinary result usability and origin bounds. The
[two-input control](../tests/fixtures/result_recovery/row_step/callback_supplier.vro)
keeps both possible loans live through one concrete pointer type. The generic
route also needs target adaptation. The two-input control now specializes
`first[T,U](T,U) -> T` and `second[T,U](T,U) -> U` to the same concrete
pointer using their checked publication obligations. Both actual argument loans
remain possible at the indirect call, regardless of which formal type the named
function returns. A generic helper can match the policy result and add a record
wrapper and scalar metadata while preserving the tag and owner. The fixed
[generic row step](../tests/fixtures/result_recovery/row_step/fold.vro) now carries
its prefix and tail through the same boundary as the callback result. The [owned-loop control](../tests/fixtures/result_recovery/row_step/owned_loop_main.vro)
now consumes a generic cursor into a List and resumes from its actual remainder.
The general fold still needs iterator and store traits and a fallible callable
that acquires the item and mutates the state.
Keep retry of the original refused owner and abandonment with exact cleanup as
acceptance controls. Add the full fold and then lending as their dependencies become
available; do not bypass generic destruction through special collection permissions.

Use an existing required behavior to select a dependency-closed compiler slice.
Name the exact source and observable success, rejection and cleanup outcomes;
complete parsing, rigid definition checking, diagnostics, checked lowering and
native execution together. A smaller executable caller can qualify its named route
without qualifying the larger specimen from which the requirement came. The
[implemented reference](language.md#accepted-core-work-not-yet-implemented) and
[conformance catalog](conformance.md#coverage-and-evidence-navigation) own those
boundaries, including remaining source-spelling differences.

Qualification must establish useful precision, diagnostics and cost across these
programs; it does not establish that their selected ownership/API model is the best
fit for every application. Review a coherent alternative when a concrete workflow
suggests a material benefit, without requiring an unsafety counterexample first.
Preserve qualified finite routes while measuring the affected checker path. New
design-only source needs a named contract, composition or comparative question,
not simply an unimplemented feature. A hash map is not a prerequisite for qualifying
the existing collection/recovery programs.

### Open design evaluations

Only unchosen alternatives belong here. Accepted decisions are reconciled in
[Core](core-design.md), not maintained as a parallel implementation target.
Implementation limits and missing qualification do not by themselves turn selected
contracts back into open choices. Revisit a selected rule when a concrete whole-
program benefit or conflict justifies it, not to preserve an obsolete draft.

| Open question | Discriminating program or comparison |
|---|---|
| Broader reference transparency | The [selected reference-input contract](core-design.md#reference-inspection) remains the baseline. Broader operator read-through, automatic target snapshots and replacement descriptor syntax are unchosen. Compare concrete remaining friction in nested inspection, generic/helper extraction, captures, stored references and address spaces against explicit target access. Preserve actual leases and ordinary unknown-T ownership; compare complete semantics, not punctuation or a primitive-only exception. The [primary-source comparison](../comparisons/contracts.md#reference-transparency-and-source-clarity) separates current contracts from historical proposals and unfinished directions. |
| Local type notation | Compare explicit operand annotations, named generics and anonymous bounded parameters through real numeric and callback helpers. Suffixes and expression match arms are already selected; they do not decide every ascription surface. |
| Overloads | Establish public candidate formation, inference/literal interactions, ambiguity and callable-item identity on complete APIs before adoption. No borrow-failure retry, hidden clone or private-body selection. The baseline still has no overloads. |
| Rich format specifications | Default Display interpolation is selected. Compare typed presentation adapters with a format-specification DSL on real reports, including evaluation, errors, UTF-8 and allocation. Do not maintain two implicit ownership meanings for interpolation. |
| Bounded-stack recursion | Compare an affine accumulator in a streamed parser written as a loop and as direct or mutually recursive state steps. Count explicit state plumbing and distinguish optional optimization from a guaranteed tail transfer; neither may silently move cleanup earlier or allow a caller-frame borrow to escape. No bounded-stack call syntax is selected. |
| Scoped resumable control | Compare a recursive push producer converted to lending pull access by a scoped one-shot handler versus a generator/state machine. Preserve suspended loans, handler reentrancy, yielded-view validity and ordered abandonment whose Drop publishes into a surviving pool. Include actual pending-prefix/completion retry without replaying the body and an explicit foreign callback barrier. General handlers are not the assumed destination; establish source/refactoring benefit and coherent ownership before adoption, then measure native costs. [Assessment](../comparisons/contracts.md#effects-failure-control-and-suspension). |

The [reference map](../comparisons/README.md#select-reference-models) selects
countermodels; [comparative findings](../comparisons/contracts.md) own evidence and
its limits. Adopted semantics stay in Core. Storage/staging and later boundary probes
retain their existing owners.

### Storage and staging questions

The [source/research comparison](../comparisons/contracts.md#storage-staging-and-optimization-review)
separates three concerns:

- **Persistent data:** Core selects affine managed owners with explicit sharing
  for independent retained claims. Qualify failed reloads, old/new version use,
  eventual release, actual-owner refusal, full-backing uniqueness and small ranges
  retaining large allocations. The [native reload/cache controls](../comparisons/contracts.md#native-reloadcache-controls)
  distinguish compact selected copies, shared slices and whole versions; they do
  not qualify Vero's managed implementation. The
  [generic acquisition/capture controls](../comparisons/contracts.md#snapshot-acquisition-through-helpers-and-captures)
  separate repeated borrowing from an ownership fork and parameter/capture policy.
  Account for retain traffic, destruction depth, source release and reservations,
  not merely a renamed marker. Compare further region/version or copy-on-write APIs
  when a concrete retention or cost problem motivates them, without treating
  retention as compaction or introducing implicit deep copies.
- **Static computation:** Core now selects [restricted scalar const functions](core-design.md#reusable-scalar-constant-functions).
  Qualify the same decimal digit calculation in static storage and runtime use,
  definition-wide eligibility, executed-path traps, dependency cycles, recursive
  evaluation limits and source-less checked-body invalidation. Fully closed calls
  do not admit symbolic f(N) normalization or arbitrary compile-time execution.
- **Optimization:** [effect and hosted-storage contracts](core-design.md#optimization-effects-and-hosted-storage)
  distinguish source permission from private optimization facts, physical reclamation
  from observable destruction, and contingent OOM from deterministic refusal.
  Qualify allocation elimination/materialization and callback cleanup before claiming
  that an optimization preserves those contracts. Read-only access is not purity.

Resolve a concrete conflict before implementing the affected behavior, not before
all independent CPU work. These comparisons are neither a declaration that the
baseline is frozen nor a reason to design a universal memory/effect/staging system.

### Qualification paths through existing programs

The [program map](README.md#contract-topics-and-combined-programs) owns topic-to-source
navigation. Specimen guides own exact complete-program outcomes;
[witnesses](design-witnesses.md) retain distinct controls and cross-contract obligations.
Prefer those programs to a parallel demo collection or another review procedure.
The [current reference](language.md) owns support, and [conformance](conformance.md#coverage-and-evidence-navigation)
owns exact source/route evidence.

#### Example priorities

Prioritize these readable entry points without leaving other existing specimens
stale. Align and review affected programs before dependent compiler work, as
[sequenced above](#design-priority-and-implementation-order):

1. **Search and sort first.** Start with the
   [ordinary caller](specimens/stdlib/README.md#start-with-ordinary-sort-and-search)
   before the advanced slice-algorithm controls. Grow from integers to
   affine records with borrowed keys, then extract a helper and substitute a stateful
   or fallible comparator across modules. Reuse the existing partial-permutation,
   retry, stability and cleanup cases instead of writing another sort. Preserve the
   distinction between lower_bound's insertion position and exact lookup. Keep this
   progression readable as its relationships are qualified; do not bury it under
   more edge cases. The [runnable sort](../examples/basics/sort.vro) already covers
   affine rows, a concrete-error function pointer and stable retry using `Slice.swap`.
   Extend that route to arbitrary comparator errors and retained callback state.
   The method keeps split and initialized exchange internal; separate tracking of
   stored exclusive descriptors at indexed places is still a checker dependency.
2. **Integrate the records application.** Build on the
   [everyday report](specimens/numeric-report/application/README.md) and
   [text index](specimens/text-records/README.md): load, validate, sort/index, query,
   edit or reload, and report. Show when a borrowed result suffices and when an owned
   result is worth its copying or retention cost. Reuse the existing loader,
   algorithms, diagnostic recovery and completion policies; do not concatenate all
   their controls into main or invent a second parser. Carry helper extraction,
   callback substitution and retained results through this ordinary application.
   The [stored-policy progression](specimens/numeric-report/application/README.md#stored-policy-composition)
   uses a fallible typed plan and carries its computed result through writing and
   completion. Its [reference kernels](../comparisons/probes/policies/README.md)
   compare that domain model with stronger open-provider assumptions and shared GC
   environments; they do not select a Vero erasure API. Keep construction, invocation
   and completion distinct when extending providers or changing callback results.
3. **Graph traversal is the next new DSA candidate, not a delivery prerequisite.**
   Add a bounded BFS/path-reconstruction caller only if it exposes a distinct gap:
   cycles and shared subgraphs, owned adjacency storage and node IDs, borrowed payload
   inspection, and a retained path across helper boundaries. Start with fixed topology
   during traversal; compare ID-based storage with reference-based access before
   adding mutation or deletion. This does not require a graph framework, new standard
   containers, GC, concurrency or generational-handle machinery. If the existing
   records/iteration programs answer the same question, reuse them instead.

Keep normal source readable without hiding costs or invalid operations. Keep deeper
resource and abstraction pressure in the existing pipeline, closure and shared-registry
specimens; a basic DSA example need not reproduce them. Compare a credible
alternative on the same task when a choice matters, including its simpler cases and
Vero's exclusions, rather than selecting only examples that favor the baseline.
Update accepted-design specimens to the current contract, but migrate runnable
examples with the compiler. Design-only source remains labeled until its actual
entry point is checked and executed; documentation or graph checks are not that
qualification.

| Required flow | Dependencies to qualify together |
|---|---|
| Shared search → mutable sort | Generic slices and indexed shared borrowing, comparator function values, then exclusive splitting, initialized exchange and stateful/fallible callbacks |
| Owned fold → collection continuation | Coherent traits and Iterator, callable bounds, actual advanced iterator/state/error, fallible insertion preserving the uninserted owner and accepted prefix |
| Returning filter → lending collection | Origin-indexed item families, full-domain predicates, real source/storage loans, candidate-preserving errors and readiness after actual cleanup |
| Callback/resource completion | Value-capture construction, shared/exclusive/consuming invocation, ordered skipped-callback cleanup, actual held U and output suffix through completion-only retry |
| Fixed-result cache → universal producer | Ordinary explicit F storage/forwarding first; separately qualify universal applied result identity, guarded public Copy and affine inputs. Preserve construction-before-policy, policy-before-replacement and actual cleanup ordering |
| Configured policy → computed report → completion | [Fallible closed configuration and continuing state](specimens/numeric-report/application/README.md#stored-policy-composition), bounded document loading, output of the actual computed Summary, retained document/partial result on failure, and completion-only retry without parsing or policy replay |
| Text reload → managed snapshots | Affine byte/builders, independent compact copies versus retaining ranges, root/claim/lease transitions, actual-buffer recovery and fallible freeze metadata |

Prioritize CPU acquisition, calls and cleanup. Preserve qualified routes while
extending the concrete missing relationship; unsupported syntax is neither a
semantic counterexample nor evidence of execution. Broader collections, hash maps,
new language ports and accelerator implementation are not prerequisites for these
flows. A concrete device-boundary conflict still requires immediate contract review,
not deferral until a backend exists.

The numbered sections below group overlapping work, not project-wide phase gates.
Select a bounded route from its required behavior and include its missing syntax,
library and checker prerequisites. Broad labels such as Element/coarse hidden writes
or interface-only DATA are not implementation specifications: identify the missing
public fact and its producer/consumer before choosing a representation change.

### First-delivery admission

The first complete delivery is the ownership/data/abstraction core, not the full
eventual surface. Staging here is delivery order, not deletion: [core
design](core-design.md) remains the eventual-meaning owner.

| Admit to the first delivery | Later delivery after its prerequisites are qualified |
|---|---|
| Ownership, explicit references, loans, unknown-T destruction/replacement, Drop publication | Broader recursive shapes beyond admitted matching |
| Positive `@derive(Copy)`, `@must_use`, unused-value warning | Operator traits, compound assignment and closed Equal/Debug entries in `@derive` |
| Generic functions/data/inherent implementations | Declared generic defaults and broad origin elision |
| Basic coherent traits, associated types, ordinary projection/equality, Iterator/IntoIterator and the minimal std.io.Write contract | Quantified associated-family equalities and more general projection |
| Named first-order origin/type/const families with public formation domains, including the generic filtering lender and Maker.Selection[T] | Additional higher-ranked callable domains and explicit `Env` lending contracts beyond admitted witnesses |
| Function pointers, value-capture closures with explicit capture control and shared/exclusive/consuming invocation, local contextual typing and fresh invocation borrows | Additional callable forms beyond the resource and adapter witnesses |
| Return-position `opaque Trait` with precise hidden dependency indices and guarded public bounds; fully applied public invocation-result queries and named producer families for the factory/default/cache programs | Opaque fields/aliases, associated-type opacity and additional projection forms beyond those witnesses |
| Base value/reference matching, bool/integer literals and ranges, constructors, writable binding leaves, wildcards, whole bindings, contextual enum cases, early-exit declarations and lexical Result recovery | Additional convenience syntax without a complete-program witness |
| Stable callable labels, named arguments, and explicit argument-slot pipes under ordinary call preparation/cleanup | Additional named-argument or pipeline mechanisms |

These are dependency-closed goals, not independent syntax checkboxes. IntoIterator
needs ordinary associated equality; reusable callbacks need fresh invocation borrows;
resource completion needs consuming invocation; and returned anonymous predicates or
adapters need opacity. The factory/cache program also needs one result identity
across unrelated receiver borrows, conditional public Copy without excluding affine
inputs, and a publicly grounded result family for a named producer without requiring
the producer itself to be Copy. These are reconciled in Core, not default-slot
reflection or an open unknown-installer family mechanism.
Named associated families replace structural output signature witnesses; they do
not automatically adapt unchanged functions or literals. Qualify the zero-state
provider wrapper and fixed-T closures as well as the family equations. The generic
lender remains a qualification gate alongside the type/const family controls.
Pipes select one eager call argument with an explicit marker and add a specified preparation order, not another ownership
or error model; implement them after the shared call lifecycle
is coherent, rather than weakening that lifecycle for pipeline syntax.

A staged feature may move earlier when its witness becomes a prerequisite for the
current slice; record that dependency instead of silently widening the core.
In particular, int, generic slice referents, and indexed borrowing precede
exclusive lookup/splitting and ordinary mutable iteration. Section 4 qualifies the
container/alias migration; it does not postpone prerequisites needed by section 3.

Causal diagnostics and ordinary authoring checks accompany each affected slice.
Broader structured diagnostics, fix-its, and origin-elision/capture hints remain a
separate polish track unless migration exposes a concrete need. Their staging does
not defer the accepted checked-interface inspection contract and its text/JSON views.

## Chosen design baseline

[Core design](core-design.md) chooses the complete bounded CPU baseline: included
syntax/meaning, combined contracts, and explicit exclusions. Compiler support and
empirical qualification are not prerequisites for those decisions. Do not carry
competing source spellings or conditional feature proposals into implementation.

The delivery track below begins with uniform ready acquisition, ordinary borrowing-
resource destruction, and relational whole-descriptor transport. Keep the
[design witnesses](design-witnesses.md) as predetermined outcomes, not observations
retrofitted to compiler behavior. The language reference stays on actual support.
Completion claims neither optimality nor a soundness proof.

## First qualification workload: a file parser/indexer

Keep [examples/records](../examples/README.md) as the runnable baseline: retain
owned input and offsets, lend key/value views, query without retaining a temporary
search key, recover input, and re-parse after views end. Existing source uses the
current compiler's owning headers, explicit reference APIs, and native int counts. Migrate
it with the compiler, not ahead of it.
Keep independently specified output/error behavior unless a deliberately reviewed
application change is required.

The first milestone remains synchronous CPU data processing, not self-hosting,
networking, packages, hardware, or all sibling projects. Small generic and lending
witnesses extend its semantic pressure without becoming additional products.

Use runnable programs to qualify ownership, not just isolated checker fixtures. The
[resource examples](../examples/README.md#borrowed-resources-and-owned-recovery)
exercise refused-owner retry, checkout, detachment, collection cleanup and backing
reuse. The [language reference](language.md#generic-functions) owns admitted generic
transport/disposal and returning-lender bounds; the
[coverage catalog](conformance.md#coverage-and-evidence-navigation) owns exact tests
and executable evidence. Neither the examples nor finite routes complete the
larger design-only specimens.

Extend pressure beyond those bounds while preserving helper parity and actual cleanup.
The larger hooked lender also exposes substantial checker cost; reducing correlated
state/position processing remains development-feedback work, not a reason to narrow
its language contract or infer private fates. Keep the small teaching examples small;
broader design specimens remain obligations until actually run.

## Development feedback throughout migration

Compiler costs and authoring friction are checked alongside each semantic slice,
not postponed until the feature list is complete. Broader generic publication and
lending need the validity, hidden effects, and cleanup facts exercised by their
interfaces; qualify those dependencies with the affected programs rather than
requiring an unspecified complete DATA subsystem first. The current unknown-T cleanup
route is one bounded implementation, not a private-body permission or a restriction
on the accepted language. The following development-cost work can proceed without
changing source semantics or the Rust frontend/MLIR/LLVM route; the current checker
representation is not a constraint to preserve:

1. Establish phase timings and development-cost baselines on the records workload,
   shared type DAGs, and bounded generic-instance growth. Separate checking, runtime
   preparation, lowering, optimization, and linking. Use the
   [measurement protocol](conformance.md#development-cost-measurements) before
   attributing a bottleneck to ownership or selecting an optimization.
2. If representative edit–run workflows warrant it, evaluate reuse of unchanged
   compiled runtime artifacts against the measured uncached path.
   Key reuse by runtime content, resolved toolchain/target, and flags; retain matching
   native library requirements with the cached artifacts. Publish atomically, handle
   concurrent builders, and reject stale or incomplete entries. Cache misses retain
   the normal build route and semantics; there is no execution fallback or public
   cache-format commitment.
3. Evaluate a faster development optimization level and suitable debug information
   separately from optimized builds. Preserve identical source rules, checked
   arithmetic, bounds, and cleanup. Keep useful backtraces and make full debugging
   available. [Initial optimization probes](conformance.md#native-optimization-level-probes)
   found a modest build-time saving but did not measure generated-code quality or
   runtime throughput. Keep the existing default unless broader workflow evidence
   justifies a change.
4. Once public interface facts are coherent, add incremental reuse of checked work
   and affected native instances. Interface identity includes bounds, conditional
   Copy/variance, and dependency contracts; generic body changes invalidate affected
   generated code. Reuse must not recheck source under favorable substitutions or
   make an editor a second checker. No package framework is required first.
5. Make retained artifacts inspectable and reclaimable, with bounded cache storage.
   Measure peak memory, retained disk, and generated code alongside latency. Preserve
   efficient specialization; deduplicate invariant work before considering shared
   code or dispatch trade-offs. Do not introduce hidden boxing, GC, or runtime
   indirection merely to reduce compilation time.

These are planned changes, not delivered profiles, caches, or performance claims.
The [backend reference](backend.md) describes the existing build route.

## 1. Close the semantic migration boundary

Implement the [accepted contracts](core-design.md) rather than competing source
spellings or private alternatives. Revisit them for concrete counterexamples or
material composition costs, not merely because an older compiler behaved differently.
[Design witnesses](design-witnesses.md) expose required relationships and negatives.
The [shared-view accessors](design-witnesses.md#shared-view-results-and-descriptor-storage)
must preserve backing-data origins across Copy descriptor locals, wrappers, and
function values. Shared/exclusive Slice[T] reference receivers borrow the sequence,
not independent local reference slots; get_mut therefore composes without a
consuming lookup API. Keep Array/List owner loans and actual stored-reference leases:
ordinary slice methods neither extend a temporary owner nor erase incoming ancestry.
Reference-only generics admit referent types without a Sized opt-out; written value
positions publish their intrinsic layout requirements. The
[pattern diagnostics](design-witnesses.md#pattern-binding-diagnostics) must surface
bindings shadowing constants or empty variants and irrefutable conditional heads
without changing pattern meaning or ordinary shadowing acceptance. The
[bulk-copy witnesses](design-witnesses.md#bulk-copying-and-reservation) and
[reference-callable forwarding](design-witnesses.md#closures-and-opaque-adapters)
also precede library stabilization: ordinary generic wrappers must preserve Copy
loans, callback ownership/cleanup, and the full fresh invocation domain. Primitive
member source/count binders need checked declarations and function-value paths,
not a later specialized-body reinterpretation.

Resolve representation and algorithm details against those contracts, not by
implementing ambiguous source forms and treating the output as their meaning.
In particular, direct explicit mut argument reservation is a Vero extension that
needs its own argument/cleanup analysis. Generic Drop must have a conservative
usable-input contract before abstract callers or collections depend on it. Ordinary
borrowed-resource destruction starts with the Pool/Lease design witness. Trace a
composition failure to the contract, API, or checker representation before proposing
a restriction. Replace an inadequate representation; revise the contract when a
concrete semantic conflict or a cost comparison with a coherent alternative warrants
it, before widening the affected slice. The
[current reference](language.md#generic-functions) owns admitted resource forms and
[conformance](conformance.md#coverage-and-evidence-navigation) owns Pool/Lease and
field-publication qualification. Preserve those finite routes without treating them
as full streaming-pipeline or repeated opaque-family qualification.

## 2. Complete acquisition, calls, and cleanup together

The [current acquisition/call rules](language.md#types-and-access) and
[finite borrowing boundary](language.md#references-and-function-origins) are the
migration foundation. [Conformance](conformance.md#coverage-and-evidence-navigation)
owns their qualified source/native cases; that evidence does not complete interface-only DATA,
the full hidden-effect boundary, general repeated/exclusive publication, or the
remaining matching slices.

Preserve owning headers, ordinary reference values, bounded shared-input plans and
checked acquisition while completing callable and modular invocation. Borrowed target
binders and their initializer requests remain a separate frontend slice; shared-input
borrowing does not supply general operator read-through or managed-storage projection.
Keep frozen addresses, whole-boundary
activation, no first-class reservation value, cancellation before crossed cleanup,
and genuine retained-loan negatives. Resource guards remain independent of access
authority; result-qualified readiness grants no underlying-slot or inverse
Result-to-Slot privilege. Machine by-address passing does not change source
ownership. Do not restore nonowning parameter modes or recheck generic source during
specialization.

Preserve grounded publication, real dependencies, and conservative invalidation
while completing interface-only DATA and hidden effects. Do not bootstrap recursive
source-less proofs or turn whole-family transport into public per-member authorization.
The [current reference](language.md#references-and-function-origins) owns the finite
transport/disposal bounds and collection limits; conformance owns their qualification.
Extend the closed whole-operation argument before admitting opaque projection or
invocation through new generic capabilities.

Preserve whole-affine-value relationships at generic transport boundaries before
broadening destruction. Per-descriptor supplier unions can retain every possible loan
while losing which hidden payload and destination belong to the same current value.
Later cleanup cannot reconstruct that relation. Preserve the relationship between
an entire transported value, its current referents and its possible destinations.
A newly borrowed child must retain its actual storage guard without making a sibling
appear to alias merely because their separate possible-address sets overlap; neither
may acquire conflicting exclusive access. The
[architecture](compiler-semantics.md#loans-and-storage-contents) owns the representation
of these relationships. Extend declared descriptor effects and unbounded publication
without flattening them into independent supplier unions. Track coherent alternatives
and nonduplication across coexisting outputs, including returned owners and continuing
mutable whole-value slots, through ordinary bindings, wrapping, initialized exchange,
joins, and loops. Concrete mutation must update or invalidate
affected relationships without dropping real dependencies. Old pointer snapshots and
loan-issuance sites are not current storage incidence.

Extend joint whole-family qualification to unbounded member-cleanup prefixes:
ending one carrier must not end its published descendants or hide a surviving
sibling. Actual hooks and current post-hook fields remain authoritative.

Extend beyond the admitted concrete lease route toward general nested Exclusive
storage/publication, Element/coarse hidden effects, post-hook recovery and broader
container error recovery. Preserve the separation of alias provenance, physical
storage and outside loans. Replace inadequate abstractions rather than layering
local exceptions; retire superseded proof routes after their responsibilities migrate.

Review diagnostics and ordinary authoring during each boundary change. Show the
original acquisition/borrow, affected storage, and later use or destructor causing
a conflict, with related spans. Implementation of structured diagnostics, fix-its and origin-elision/capture hints
remains a separate polish track. Their staging does not postpone the chosen
[checked-interface inspection](core-design.md#checked-interface-inspection) contract. An invalid
program, a checker precision limit, an unsupported facility, and a toolchain failure
need different diagnoses. Make checked public contracts and derived
type properties inspectable apart from bodies, using the same checked program; do not
introduce a separate specification input or semantic checker merely to support
interface review. Its declaration/node selectors, public-versus-local fact boundary,
text/JSON views and explicit-versus-implicit binder distinctions are chosen in the
core, not decisions waiting for the future diagnostic framework.

Complete partial initialized records and generic custom Drop with the value/reference
migration. Preserve the new disposal timing and explicit Copy promises in callers.
Preserve exact-hole repair, no affine-field extraction through a Drop ancestor,
and held-result checks against remaining cleanup. Preserve pre-arm disposal of selected pattern residue while keeping match support
through the surrounding full expression, pre-branch bool-condition cleanup, and per-operand logical cleanup while completing
the remaining pattern-control forms. Freeze decisions before destruction and keep
earlier outer call preparations outside each inner region. Preserve
[Copy-only consuming patterns](design-witnesses.md#copy-bindings-under-custom-drop):
dispose the intact Drop owner at pattern completion, without skipping its hook
or destroying omitted fields separately. Preserve stored-descriptor leases, per-node
Drop/access checks, guarded retry state and persistent selected declaration cleanup
order as callable values broaden ordinary authoring.
Qualify whole-reference transfer versus
[stored-slot lending](design-witnesses.md#reference-matching-and-stored-descriptors),
and [guard view/storage lifetimes](design-witnesses.md#pattern-guards), before claiming
the corresponding pattern slice. These slices share acquisition, exhaustiveness,
and cleanup rules, but need not land in one commit.

### Uniform acquisition and ordinary borrowed-part delivery

Public named access views, narrowed hooks, mutability-parametric accessors, and
computed/yielding projections are excluded from the chosen baseline. Implement
ordinary split-part factories and composed guards, not a speculative field-set system.
The [authoring witnesses](design-witnesses.md#numeric-layout-and-authoring-checks)
and [pipeline specimen](specimens/streaming-pipeline/README.md) exercise these APIs.

1. Preserve the shared readiness predicate across supported owning Copy/Move
   acquisition, completed values, installation and initialized exchange; carry it
   into captures and other future owning forms. Keep ordinary reference creation
   checks at formation and deferred-reference checks at activation. Do not restore
   suspended local transport or storage-only swap/replace entitlements.
2. Preserve whole-descriptor identities and same-typed affine permutations.
   Distinguish borrowed-slot lending from detached ready owners. An independent
   long child can survive, but its suspended parent cannot be reacquired.
3. Check Drop and all post-hook fields as ordinary ordered effects. Permit ready
   borrowed-resource return to a surviving pool; preserve the backing loan there.
   Carrier destruction must not erase surviving descendants or storage leases.
   Retain held values, conditional initialization, and actual cleanup access.
4. Qualify the abstract returning filter, not just concrete Frame or count-only
   controls. Accepted opaque family items retain their index; rejected complete
   cleanup must leave no receiver-dependent retainer before retry. Preserve the
   full family domain, without a restoration clause or inverse-origin shortcut.

Each delivered slice includes checking, native lowering, causal diagnostics,
the current-reference update, affected CLI paths, and required gates. Do not claim
support from draft IR or add Copy/static/boxing/unsafe workarounds, context threading,
or unconditional ready-on-return resets. The [core contract](core-design.md#acquisition-retention-and-recovery)
owns meaning; this sequence chooses implementation order, not another specification.

### Source migration is semantic, not textual

Explicit dereferencing now uses `deref` in the compiler. Borrow types and
expressions still need the `ref`/`mut` syntax cutover and target-binding work.

| Earlier construct | Semantic migration |
|---|---|
| Unmarked affine `x: T` reads | Choose `x: ref T`, a borrowed view by value, or genuine owned T from intent |
| Caller-dependent `mut x: T` | Choose a fixed `mut x: T` target binding (normalized input mut T, explicit mut call argument), descriptor value `x: mut T`, or owned `var x: T` from intent; identical text does not preserve the retired protocol |
| `move x: T` / `move mut x: T` | Owned `x: T` / locally writable `var x: T` |
| General move expression | Keep when exact-value acquisition rather than implicit preparation is intended; Copy-or-Move and readiness still apply. Remove only redundant uses, not the selected escape hatch |
| Earlier unbounded free-function adjustment | Use bounded shared-input views and explicit exclusive children or target binders; ordinary descriptor inputs copy under declared Copy evidence or move, including at known exclusive inputs, and no access-failure retry occurs. Do not restore caller-dependent parameter modes |
| Default read match | `match ref value` or `match mut value`; value match now acquires |
| Structural nominal Copy / no_copy proposal | Affine default; mark intended structural Copy declarations positively |
| Lexically retained resource | Keep a named `_guard`; wildcards and remainders now release immediately |
| u64 resident length/index/capacity | int; preserve fixed widths for file/wire/domain quantities |
| Private direct-call authority facts | Ordinary interface guarantees; do not leak target-specific permissions |
| Callable-only opaque types | General opaque return machinery with explicit dependency contracts |
| Suspended local/aggregate/capture transport | Require the acquired value's promised access everywhere |
| Storage-only initialized exchange | Check full target readiness at activation; preserve origin invariance |
| Value-default, first-use-ordered inferred capture | Omitted lists infer shared/exclusive/owned demand in stable declaration/path order; explicit value entries and fn[..] choose snapshots/transfers. No escape-driven policy change |
| Capture `[move var x]` | `[var x = move x]`; `[move x]` remains forced transfer, while `[x]` acquires ordinarily and `consume fn` controls invocation only |
| Explicit-only consuming literals and `mut fn` literal prefixes | Plain `fn` infers shared/exclusive/owning environment access from checked capture demands; bounds still publish their invocation contract. Explicit `consume fn` forces owning cleanup even for a read-only body; capture ownership and slot writability remain explicit |
| Value `Slice`/`SliceMut` descriptors | Shared/exclusive references to one referent type `Slice[T]`; ordinary get_mut/split_at_mut, no consuming aliases |
| Container `at`/`set` methods | Checked indexing and indexed assignment; preserve method-call effects explicitly when RHS-first replacement changes their order |

Migrate the standard library, examples, diagnostics, and tests with each change.
Do not retain aliases, dual modes, runtime fallbacks, or permanently tolerated old
syntax. Intermediate committed slices must remain honest, runnable subsets; revise
the implemented reference at the same time. Documentation alone does not deliver
a source/native change.

## 3. Complete ordinary abstraction and borrowing

Complete public Copy/Sized/outlives requirements with coherent traits,
ordinary associated types, and named first-order origin/type/const families with
recursive finite layouts. Check bodies once with rigid parameters. Complete omitted literal origins
from independently expected callable interfaces before declaration defaults;
annotations must preserve
those fixed/fresh relationships. Family well-formedness and higher-ranked bounds
must use the declared invocation domain, not force borrowed values to static.
Separate source validity from the finite native instance closure reachable from
actual compilation roots. Diagnose proved unbounded expansion separately from an
implementation resource budget; accept finite permutations and resets.

Deliver ordinary mutable iteration and a buffer-reusing lender with a filtering
adapter. Returning one candidate must retain its loan; rejecting it must end the
candidate's actual cleanup before reborrowing. Trait syntax without these combined
programs is not lending support. Related negatives must fail for their real reason,
not merely because a construct is unimplemented.

Unify named callable records, anonymous capture environments, function pointers,
and return-position opaque types. Preserve one hidden concrete type per position,
public dependency/variance properties, demand-inferred capture access in stable
declaration/path order, explicit writable/shared/exclusive/forced-move entries and initializers
with an optional value-acquired remainder, inferred shared/exclusive/owning invocation,
explicit public callable bounds and optional forced consuming cleanup, first-order
origin binders, full-domain interface adaptation,
and no hidden heap promotion. Lower selected capture places from the checked
program and qualify the [capture/helper boundary witnesses](design-witnesses.md#capture-places-and-helper-boundaries),
not private callee-body precision. Receiver lending uses actual environment storage.
General opaque returns and associated type equalities must support ordinary library
adapters, not just closures with fixed scalar signatures. Include the
[trait factory library and imported consumer](specimens/closures/README.md#trait-factories):
default-method result families retain published dependency indices and full domains,
explicit implementation output refinements remain public, and generic clients use
only requirement guarantees.
Named associated outputs remain available for extra downstream bounds; anonymous
method outputs do not imply broader associated-type opacity.

Qualify the existing [factory/cache program and expected outcomes](specimens/numeric-report/application/README.md)
through ordinary inferred helper calls as well as explicit metadata controls.
Named-family equations, guarded result Copy, fully applied public queries and
forwarding of affine owners must compose with the same callable/cleanup boundary.
Qualify the [distinct family/query controls](design-witnesses.md#named-first-order-family-controls):
full public formation domains, no implementation-only narrowing, rigid fully applied
heads, unresolved invocation type/const rejection even for constant output, and the
shared finite normalization budget. Preserve generated opaque families and universal
known-output contracts. The scalar adapter borrows actual C; the affine adapter
owns it, preserving selection → producer/environment → policy cleanup. Qualify these
together rather than expanding the unexecuted corpus. The specimen guide owns exact
installation and destruction traces; adopted design is not execution evidence.

Build on the qualified tuple, splitting, optional lookup, mutable cursor and nested
displacement routes without treating them as delivery of Iterator traits, for-loop
syntax or general opaque-family lending/publication. Their exact admitted shapes
belong to the [current reference](language.md), with source-specific routes in
[conformance](conformance.md#coverage-and-evidence-navigation). Preserve actual
slot leases, suspended parents, backing owners and eager argument cleanup while
adding adapters and consuming callbacks. Complete general trait implementation
signature inheritance separately: an omitted result inherits the requirement,
not declaration-fixed void, and bare untyped parameters inherit its binding forms
without changing the normalized caller contract.
Add named variant payloads, Array[T,N], bounded const expressions,
fixed operator traits, the remaining indexing APIs, and library-based for loops in
their dependency order.
`@derive(Equal)` joins the fixed equality surface with its closed structural
implementation and recursive/generic requirement rules.
They do not justify arbitrary compile-time user execution or operator overloading.
Complete named-argument and explicit-slot pipe elaboration only with their
evaluation, acquisition, and cleanup rules, including nested receiving calls and
abandonment before versus after delivery. Keep new surface tied to the same checked representation.

## 4. Qualify useful resources, costs, and authoring

Move Bytes/ByteView onto generic containers/slices, preserving native int size/index contracts.
Preserve byte/text distinctions, explicit conversions, empty no-allocation behavior,
zero-sized element obligations, and allocation-refusal ownership. Prefer inline
container metadata; measure allocation counts rather than claiming it zero-cost.
Build on the [current byte APIs](language.md#bytes-and-builtins) and their
[allocation evidence](conformance.md#coverage-and-evidence-navigation) while completing
generic List/Slice forms. The [container contract](core-design.md#4-nominal-data-and-ordinary-containers)
owns default typed refusal and actual-owner recovery, not a separate roadmap
definition. Migrate ordinary allocating constructors, growth, compact copies,
freezing and interpolation together with callers; remove equivalent allocation
try_X aliases without touching numeric/bounds/uniqueness/callback-failure APIs.
Qualify full reservation coverage (count/layout/ZST/metadata), unchanged state on
refusal, and affine constructor-owner return through helpers/recovery/cleanup.
Fixed callback, Display and Drop interfaces must not gain undeclared allocation
errors. Result/signature/branch/error-payload ABI costs remain unmeasured.

Migrate immutable managed Text and persistent storage alongside affine TextBuilder,
not by treating existing structural Copy as a retain/release implementation. The
[root/claim/lease contract](core-design.md#managed-backing-and-recovery) requires
conditional payload cleanup, weak-upgrade/extraction ordering and retained loans
through final release. Current Copy-family shortcuts cannot assume managed cleanup
is effect-free; resolve those transitions in checked IR before emission. Qualify
compaction, full-backing recovery and freeze refusal through the existing text
program before claiming managed storage delivered.

Qualify [checked interior storage](core-design.md#checked-interior-storage) through
multiple readers, Busy under an active writer child, actual affine extraction,
reentrant displaced-owner cleanup and Shared nonlast release. Ordinary private
records do not inherit its published primitive access envelope. Keep guard-storage
leases and conditional payload readiness in the checked representation.

Implement explicit writers and buffered/scoped completion APIs. Qualify nested
acceptance accounting, repeated flush after an inner flush failure, success-value
cleanup when finish fails, and target-correct released-versus-retryable handles.
The [text report](specimens/text-records/README.md#resumable-text-delivery) also
requires retry at an interior-scalar byte cursor without Text slicing, replacement,
rerendering or losing the continuing buffer's accepted bytes.
The separate [retained-result policy](specimens/streaming-pipeline/retained/lib.vro)
keeps U across repeated completion failure; retry never reruns the body. Qualify
abandonment without flush as well as successful delivery. Do not change with_buffer's
intentional destruction of U to make this alternative pass.
Drop never certifies completion or durability. Keep ordinary print conveniences
and a size-printing path; do not discard useful application ergonomics for purity.

Refine formatter layout once syntax stabilizes, using edited examples to guide
vertical spacing rather than applying a blanket rule after closing braces.

Measure optimized direct/indirect calls, small/large values, borrowed descriptors,
container growth, generic cleanup, code size, and checker scaling. Vary program
and data size; compare independently specified workloads rather than assumed
LLVM optimization. Evaluate human/agent edits such as helper extraction, generic
wrapping, callback substitution, borrowing repair, and partial-write recovery.
Do not count a clone, box, unsafe escape, or deleted requirement as a successful
repair unless it is explicitly part of the task. No evidence currently establishes
that the redesigned syntax outperforms alternatives in authoring or execution.

[Conformance](conformance.md) owns actual commands and platform checkpoints.
The records CLI and native/debug/release gates remain required for affected code.
A design witness is a future behavioral obligation, not an executed test or a quota
for permanent suite growth. Reuse existing distinct protection; add tests for real
uncovered risks.

## 5. Reconsider excluded extensions only at their boundaries

These project contracts remain incomplete beyond CPU delivery. A narrow first
delivery does not justify postponing a design conflict with the shared core; settle
such conflicts before dependent interfaces harden. They are not currently accepted
source forms or implemented capabilities.

| Boundary | Unsettled contract / discriminating program | Not implied by adoption |
|---|---|---|
| Custom allocation | Owner-carried matching policy, hosted default, generic allocator/storage parameter; exercise one custom allocator before freezing its API | Allocator parameter in every function |
| Foreign embedding | An aligned foreign-owned block buffer parsed into retained record views, then moved through a generic helper: settle initialization, alignment/provenance, owner stability, allocator lifetime and paired release. Add C layout/callback/no-unwind/FP contracts before exposing those interfaces | Native-language package imports, ordinary references to packed/MMIO storage, or stable Vero ABI |
| Freestanding | A kernel/filesystem block parser over caller-owned fixed storage, explicit entry/linking and a runtime dependency audit. Explicit providers must not pull in unused hosted defaults. Specify raw/uninitialized/volatile access separately from safe initialized references | Complete OS standard library or an already usable kernel toolchain |
| Concurrency | A server request-buffer handoff or database page write: specify transfer/shared-use eligibility, cleanup executor, refusal and storage protection through quiescence, including a submitting callback whose environment would otherwise die first | Universal scheduler, actors, async syntax, or atomic RC proving payload safety |
| External/accelerator access | Qualify [ordinary-code composition and completion](#ordinary-code-gpu-authoring) before freezing affected interfaces; retain actual storage until quiescence even if a user handle is discarded | All backends at once; a universal tensor/shape/scheduling language |
| Dynamic erasure | The [event service](specimens/event-service/README.md) uses an application enum behind an unchanged generic host. The [synchronous callback comparison](../comparisons/contracts.md#synchronous-event-composition) shows an application enum and owned erasure both support fresh borrowed events, private resource state, actual capacity refusal and removal through an unchanged generic host. Distinguish unchanged library source from unchanged concrete registration vocabulary. Evaluate assembly burden or genuinely independent runtime providers; compare separately owned backing and owned erasure. Settle allocator refusal, full invocation domains, actual loans and cleanup before selecting an API | A scalar report plan, private provider fields or runtime configuration alone requiring erased owners; universal trait objects or plugins as prerequisites |
| Editor/package tooling | Shared checked facts, rename/navigation through generated identities, a multi-module library/application test workflow, dependency identity/locking and offline resolution. Stable API artifacts and declared deterministic build inputs are already selected in Core, not delivered | Persistent semantic platform or self-hosting |
| Operational restrictions | Compare opt-in closed ceilings with narrower operation-specific contracts, separate from access, concurrent sharing and representation. Use a host/restricted numeric scan, including an empty scan whose owned callback logs only on Drop, input acquisition, defaults, indirect calls, error paths and recursive cleanup. Unknown behavior grants no guarantee; no-wait is not a deadline | An already specified source effect facility, general inferred rows/handlers or one universal target execution model |

Safe references need a documented operational memory model, not only consistent
signatures and rejection examples. Start with a bounded single-threaded core that
combines descriptor transfer/reborrowing, initialization, outgoing loans, cleanup
publication, checked interior guards and managed final release. Check permitted
continuation as well as rejection, including a destroyed carrier whose published
loan survives. Relate the model separately to source elaboration and checked/native
transitions: a model supplied with resolved loans does not validate their inference.
This need not settle the concurrent model before independent CPU qualification.
Before aggressive aliasing assumptions or public unsafe APIs, additionally settle
provenance, alignment, interior mutation and foreign access; mut spelling alone is
not that contract. Keep solver/proof tools optional; source safety cannot rely on
an unqualified solver.
Before proposing verification interfaces, select a concrete property and state its
assumptions, memory model, and trusted lowering/runtime boundary. Reuse authoritative
checked facts rather than reconstruct semantics in a separate tool. A proof against
a specification does not establish that the specification matches the user's intent,
or verify the compiler that lowers it. No proof DSL, plugin framework, or new modeling
language is required by this core.

For a future computed-access proposal under the core's scope boundary, use a
transformed-value accessor, not only stored-field borrowing. Compare an owned result, callback, and
explicit guard against a yield-once projection, including post-access effects,
abandoned control flow, cleanup, and failure; writeback is not resource completion.
No projection feature is adopted by that comparison. A concrete workload benefit
and a coherent contract can justify adoption before implementation; native delivery
must represent those effects and qualify checking/frame/allocation costs rather
than import another language's access conventions piecemeal.

### Ordinary-code GPU authoring

The [authoring goal](constitution.md#source-and-abstraction) spans CPUs, GPUs,
TPU-class tensor accelerators and other compute targets using ordinary functions,
structured data, generics and helper composition, with routine hardware mechanics
handled where safe. Shared semantics need not force CPU tasks, GPU parallel work
and tensor/graph compilation into one execution model. Reuse is worthwhile only
when its semantic, diagnostic and runtime complexity earns its authoring benefit.
Prefer a bounded portable bulk-operation comparison with optional placement policy,
not an assumed universal runtime or automatic parallelization of arbitrary loops.
The accepted [observable-work constraints](core-design.md#portable-execution-and-observable-work)
permit routine automatic scheduling while retaining public ownership, failure and
completion boundaries. Broad hardware intent does not require simultaneous backend
delivery or lowest-common-denominator semantics.
Core selects [four independent admission dimensions](core-design.md#portable-execution-and-observable-work).
Address-space formation, the concurrent memory model and the mechanism for
restricting operations still need specifications; this architecture does not deliver
an accelerator API, scheduler or backend.

Before stabilizing parallel/device interfaces, compare complete programs for
map/reduction, stencils or simulation, structured-data processing, and irregular
work. The [boundary witnesses](design-witnesses.md#parallel-and-device-boundary-compatibility)
check the shared core: public generic/callback requirements, actual disjoint access,
capture and consuming-environment cleanup, reduction/error ordering, and owned or
scoped external-storage retention. Address-space/layout and numeric capabilities
must not silently change ordinary source permissions or strict arithmetic.

Include a tensor composition and matrix multiplication with explicit shape/dtype
requirements alongside these array and irregular workloads. Compare host versus
device residency, transfer and aliasing, static versus dynamic shape admission,
layout specialization, and transitive legality through generics and cleanup.
Specify precision, accumulation, reduction grouping and relaxed arithmetic before
claiming equivalent results across targets. Compare immediate submission refusal,
execution failure, synchronization and cancellation while the runtime may still
retain storage; a Result error is not a quiescence proof. Device error payloads
need target-legal representations and an explicit host reporting boundary, not
an assumption that arbitrary Vero resources can travel off-device.

A concrete conflict blocks the affected core decision, not independent CPU work.
The present bounded assessment finds extension requirements, not such a conflict;
continue the CPU acquisition/call/cleanup priority above. Missing device syntax or
an unavailable backend does not establish a flaw in an accepted CPU contract.

Choose the eventual source model through whole-program and refactoring comparisons,
not by copying a per-thread kernel surface and assuming wrappers will supply the
ordinary-code experience. Then qualify an end-to-end backend and a materially
different target before freezing portability interfaces. Keep specialized schedules
and hardware operations available where justified without making them prerequisites
for basic programs. Source compatibility, safe external access and measured
performance portability remain distinct claims; this direction delivers none of
them merely by being documented.

## Decisions deliberately outside the next core

The [core-design scope boundary](core-design.md#deliberate-boundaries) owns excluded
facilities; section 5 above owns future directions and boundary probes. Reopen an
affected choice for a concrete counterexample, material cost or authoring need,
and reconcile it at the core owner before dependent implementation. Preserve the
goal, not a past mechanism.
