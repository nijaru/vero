# Roadmap

The [core design](core-design.md) is the accepted value/reference redesign.
The [language reference](language.md) describes the partially migrated compiler.
This roadmap separates completion of the chosen language from replacement of that
implementation. It does not preserve superseded semantics, declare draft features
delivered, or assign release dates.

## Design priority and implementation order

The accepted baseline is the implementation target, not a claim that the language
is fully validated or stable. Prioritize end-to-end qualification of existing
programs over expanding the design-only specimen set. Resolve a concrete semantic
conflict or material authoring cost at its contract owner before implementing the
**affected behavior**; independent migration can continue. There is no project-wide
design sign-off gate, and compiler limitations do not by themselves reopen a choice.

### Readiness and qualification focus

The owned-fold and lending-collection programs already have chosen acquisition,
failure and cleanup policies. Their remaining unsupported forms are implementation
dependencies, not evidence that another collection API must be designed first.
The owned fold needs ordinary traits, associated types, callable values and loop
control; the lending variant additionally needs origin-indexed result families and
retained-candidate loans. Those dependencies must compose with generic destruction,
not bypass it through special collection permissions.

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

These questions are **open, not adopted changes or an implementation queue**.
The linked core contracts remain the baseline until an alternative is deliberately
accepted and reconciled there. Prior recommendations and reviewer agreement do not
settle them. Research a question when it affects a concrete design task; independent
implementation of accepted behavior need not wait for this list to be exhausted.

| Question and current contract | Comparison that can resolve it |
|---|---|
| **Propagation spelling:** [Result propagation](core-design.md#11-errors-hosted-entry-and-io) selects prefix try; [current support](language.md#accepted-core-work-not-yet-implemented) differs. Should the intended surface use postfix ?, prefix try, or both? | Compare the complete [loader](specimens/error-composition/README.md) and [numeric report](specimens/numeric-report/README.md), including chained projections/calls, error adaptation, binary operands, pipes, nested Results, formatting and temporary cleanup. Keep lexical catch separate; aliases need a concrete authoring benefit, not an invented runtime penalty. |
| **Printing and message formatting:** [hosted I/O](core-design.md#11-errors-hosted-entry-and-io) specifies conveniences and explicit failure policies. Which text-first print/newline/error policy and streamable formatting API best serve ordinary messages? | Compare a greeting and a real multi-field report, including output/flush failure, borrowed temporaries and allocation. Separate diagnostic Debug, exact bytes and user-facing messages; assess ordinary library solutions before requiring new syntax. Neither fatal void-returning print nor interpolation is adopted by this question. |
| **Names and library facades:** [module lookup](core-design.md#declarations-modules-and-lookup) excludes item imports/re-exports; [function-value application](core-design.md#declaration-scoped-applications) selects one instantiation. Would explicit facades or static declaration aliases avoid repeated wrappers and qualification? | Refactor a public library and an imported generic callback. Compare selective imports, explicit re-exports and static declaration aliases while tracking canonical type/trait identity, coherence, labels, defaults and opaque result identity. This does not require deciding a package system. |
| **Capture and reference preparation:** [captures](core-design.md#contextual-closures-and-captures) default to shared places; [reference inspection](core-design.md#reference-inspection) is bounded. Would borrow-strength inference, an owning capture remainder, or additional type-directed preparation reduce routine ceremony? | Compare stored, escaping and lending callbacks with Copy snapshots, affine resources, mutable slots and transported references. Separate capture acquisition from inferred invocation access; expose changed dependencies, source usability and destruction timing rather than inferring ownership from escape. |
| **Inference under refactoring:** [declaration applications](core-design.md#declaration-scoped-applications) combine local inference, fallback defaults and contextual constructors. Is their source predictability worth the interaction? | Use the [loader's contextual-default controls](specimens/error-composition/main.vro): qualification can change snapshot preparation into reference retention. Compare operand freezing and alternative contextual rules across direct calls, factories and function values; freezing may reject rather than retarget a default. No replacement is selected. |
| **Expression and local type notation:** [control](core-design.md#5-matching-destructuring-and-control-flow) and [generic interfaces](core-design.md#6-generics-methods-and-requirements) choose explicit blocks and named bounds. Would expression arms, local ascription/numeric shorthand or anonymous bounded parameters improve complete code? | Refactor matching, checked arithmetic and generic callbacks. Distinguish typing an operand from converting a result, preserve place identity and cleanup regions, and compare named generic application against anonymous parameter slots. Constant evaluation is a separate question below. |
| **Optional sequencing:** [propagation](core-design.md#11-errors-hosted-entry-and-io) is Result-only. Would Option-to-Option propagation improve lookup pipelines enough to justify another carrier? | Compare nested lookups, let-else and ordinary ok_or, including affine payload cleanup and the Result boundary. Do not invent an error for absence or silently convert Option to Result. |
| **Lending loop authoring:** [iteration](core-design.md#5-matching-destructuring-and-control-flow) distinguishes independent iterator items from invocation-indexed lending. Can a declaration-selected protocol or explicit adapter improve lending loops? | Compare while-let, callback and loop forms over the existing [lending selection](specimens/stdlib/README.md), including retained rejection and reborrowing. Preserve the per-invocation loan and opaque family contract; do not guess permissions from use. |

The [reference map](../comparisons/README.md#select-reference-models) selects
countermodels; [comparative findings](../comparisons/contracts.md) own evidence and
its limits. Keep conclusions there and adopted semantics in core-design, not in
parallel proposal specifications. Storage/staging questions below and later boundary
probes retain their existing owners.

### Storage and staging questions

The [source/research comparison](../comparisons/contracts.md#storage-staging-and-optimization-review)
separates three concerns:

- **Persistent data:** compare affine owners with selected copies, explicit shared
  immutable backing/owned ranges, reusable managed data by default, and region/version
  owners on document reload and cached-result retention. Include failed reloads,
  old/new version use, eventual release, small slices retaining large backing, and
  mutable-owner recovery. The [native reload/cache controls](../comparisons/contracts.md#native-reloadcache-controls)
  distinguish compact selected copies, shared slices and whole versions. The accepted
  Text APIs already specify independent owned copies. The
  [generic acquisition/capture controls](../comparisons/contracts.md#snapshot-acquisition-through-helpers-and-captures)
  separate repeated borrowing from an ownership fork and distinguish duplicability
  from parameter/capture policy and generic-domain defaults. Compare explicit affine
  shared handles, opt-in retaining acquisition and managed-data defaults with the same
  compaction, actual-owner refusal and unique-versus-copy recovery. Retaining Copy
  must account for source-owner release/extraction and reservation guarantees, not
  merely change a marker. No shared-data API or default change is adopted yet.
- **Static computation:** named decimal capacity and ordinary arithmetic suffice for
  the current formatter/report bounds. Keep the operator-only constant contract.
  Explicit closed-scalar const functions are a candidate when a consumer needs one
  reusable computation at runtime and in static layout, not merely a named number.
  Eligibility, executed-path failures, cycles, limits and body dependencies must be
  specified before adoption; symbolic f(N) equality is a separate commitment.
- **Optimization:** [effect and hosted-storage contracts](core-design.md#optimization-effects-and-hosted-storage)
  distinguish source permission from private optimization facts, physical reclamation
  from observable destruction, and contingent OOM from deterministic refusal.
  Qualify allocation elimination/materialization and callback cleanup before claiming
  that an optimization preserves those contracts. Read-only access is not purity.

Resolve a concrete conflict before implementing the affected behavior, not before
all independent CPU work. These comparisons are neither a declaration that the
baseline is frozen nor a reason to design a universal memory/effect/staging system.

### Cohesive syntax and semantics refinement

Use the [semantic invariants](core-design.md#0-semantic-invariants-and-design-choices)
as the common boundary, not as a reason to freeze every current convenience policy.
Refine the surface in dependency order:

1. Establish value acquisition, initialized storage, access, actual dependencies,
   cleanup and failure independently of spelling. Separate these invariants from
   chosen rules such as explicit call borrowing or capture defaults.
2. Design bindings and reference values together with calls, patterns, captures,
   receiver adjustment and result origins. The selected `ref name` / `mut name` place-binding leaves
   use ordinary reference inputs; descriptor transport remains a plain binding.
   Known shared and primitive inputs now admit bounded reference inspection, with
   jointly resolved inference fallbacks and primitive literal context. Exclusive
   descriptor inputs remain exact. Qualify direct, generic, pointer and piped
   preparation, scalar reads versus comparison borrows, and real slot leases
   together; this is not default borrowing or a second parameter protocol.
3. Review anonymous-function inference, declaration applications and opaque contracts
   against that same model. Owning invocation inference now follows
   checked capture demands, not capture upgrades or escape requirements. Explicit
   capture overrides can keep a shared-inference remainder; local generic arguments
   infer before jointly arbitrated fallback defaults. Trait implementation headers
   may inherit components only from their selected declared requirement; qualify
   binder alpha-renaming, labels, reference binding and opaque refinements together.
   Preserve independently declared named interfaces, one function-value instantiation
   and exact descriptor transport. Keep explicit consuming cleanup available for read-only guards. Mutability-polymorphic
   access remains a separate design question; it does not follow from place binding.
4. Review control, error composition and resource APIs with actual success/refusal/
   retry state. Distinguish source indentation from callback boundaries, error routing,
   destruction and external completion. A shorter type is not a substitute for a
   clear recovery contract. The selected lexical Result handler now uses ordinary
   irrefutable patterns and match-head cleanup, not an exception scope or successful
   try's temporary region. Qualify operand exits, earlier prepared arguments and
   actual retained completion values together. Current subset catch has
   [native ownership and control-flow evidence](conformance.md#coverage-and-evidence-navigation),
   not qualification of prefix try, pipes or the complete retained-completion
   specimen. Text.try_append keeps recoverable
   growth under the existing valid-Text abstraction; qualify borrowed-prefix inspection,
   pure errors, later refusal and source reuse without adding self-range permission.
   Fallible observers preserve actual generic errors and capture cleanup; distinguish
   per-callback progress from retained report cursors, not an inferred retry policy.
5. Review numeric shorthand, defaults and other convenience against known public
   types and policies. In particular, any proposed conversion shorthand must specify
   whether it changes an already typed arithmetic operation, not merely its result.
   The selected scalar byte spelling b'A' has fixed u8 type, not a contextual
   codepoint value; qualify consts, generic inference, integer patterns and explicit
   widening through the decimal parser/formatter and UTF-8 document grammar.
   Do not add an overload, arbitrary evaluation or hidden sharing system to save
   routine argument spelling without a corresponding whole-program benefit.

For each connected correction, specify syntax and input types, name/place meaning,
argument and capture acquisition, evaluation/control edges, origins, cleanup and
failure before adopting its surface. Check direct and indirect invocation and a
relevant helper extraction. Reconcile affected contracts and complete programs
in one design change, rather than accepting isolated attractive signatures. The
[cohesive refactor witnesses](design-witnesses.md#cohesive-surface-refactors) select
existing programs and observable outcomes; they are not another test quota or a
requirement to migrate the compiler before evaluating the design.

### Refine through programs and API changes

Use an existing complete program and a concrete authoring change as the unit of
refinement, not a feature count or isolated spelling. The streaming pipeline,
text/report, row-store, numeric, error and closure specimens provide those tasks.

1. Specify the behavior to preserve: success, relevant refusal/retry paths, actual
   ownership and progress, retained results, cleanup, and permitted costs. Apply
   relevant helper extraction, generic wrapping, callback substitution or longer
   result retention; do not impose every mutation on every task.
2. Locate the friction in the library API, syntax/inference, semantic contract,
   checker representation or tooling. Unsupported syntax is not a semantic
   counterexample. Compare coherent alternatives on the same task before changing
   a rule; neither the fewest annotations nor the current implementation wins by
   default.
3. Review the public contracts and complete affected flows. Compare reading and
   editing effort, required ownership repairs, diagnostic explanations, runtime
   costs and checking time/memory. Use actual authoring trials where possible;
   prescribed mutations alone do not establish that authors can discover a repair.
4. Reconcile the chosen correction at its maintained owner, then implement a
   dependency-closed slice through checking, lowering, diagnostics and callers.
   Prefer ordinary library operations when they express the intended relationship;
   do not normalize scaffolding or add a private permission to rescue a helper.

Keep evidence distinct: an accepted contract, reviewed source, compiler checking,
native execution and observed authoring/cost results establish different things.
Design-only source can expose a contract or API problem before its prerequisites
are implemented; it cannot establish compiler support. Native success does not
prove usability or soundness. The current reference and conformance retain those
boundaries. Keep the bounded CPU scope rather than adding specimens, language
ports or process documents merely to grow the evaluation corpus.

Use the existing substantial standard-library implementations as qualification
pressure, not as a reason to keep growing an unexecuted corpus. The [slice-algorithm specimen](specimens/stdlib/README.md)
provides complete lower-bound and stable insertion-sort source, integer controls,
and affine borrowed-record callers, sharing its algorithms with the text index.
Its first executable algorithm slice is shared search: int, generic shared slices,
indexed borrowing and environment-free comparator values; sorting adds mutable
slice references, disjoint split and initialized exchange. The compiler now has
native int, generic slice referents and checked indexed places. The executable
[shared-search module](../examples/basics/search_algorithm.vro) is qualified with
int and affine borrowed-row callers, an extracted comparator helper, unsized keys,
and results that outlive temporary query configuration. This is the named
function-pointer route, not delivery of the full trait-based specimen or sorting.
The same specimen now supplies complete lazy iterator adapters and borrowing selection, including affine refusal
and lending results that outlive temporary query configuration. These additionally
need coherent traits, standard reference forwarding, callable bounds and location-
sensitive cleanup; source review does not deliver them. The
[row-store collection continuation](specimens/row-store/README.md#fallible-collection-and-continuation)
now composes affine list growth/refusal with the same owned fold, preserving prefix,
uninserted item and tail. The separate
[lending collection policy](specimens/streaming-pipeline/README.md#collection-recovery-policy)
keeps the producer caller-owned: candidate errors retain its loan, independent-row
errors do not. Qualify both recovery/allocation disciplines before treating these
source-only cases as delivered collection support. Broader growable collections,
consumer-required lending adapters and a hash map remain later consumer-driven work,
not the next default design exercise.
Audit full algorithms and callers against independent
behavior and complexity expectations; missing allocation or indexing primitives are
not permission for unexplained helpers or a second ownership model.

The main dependency tracks are:

1. Use the [bounded ownership model](conformance.md#bounded-ownership-model) as an
   independent transition oracle, not another source checker or production evaluator.
   The compiler must qualify source acquisition, patterns, and cleanup separately.
2. Preserve uniform readiness across supported acquisition and exchange while
   completing calls and cleanup beyond the bounded
   [current borrowing/resource support](language.md#references-and-function-origins).
   Preserve concrete Exclusive population transport and composed-hook member
   cleanup while completing general resource-bearing envelopes, Element/coarse
   hidden descriptor effects, source-less recursion boundaries, and interface-only DATA. Preserve
   qualified cases from the [evidence catalog](conformance.md#coverage-and-evidence-navigation)
   without treating finite routes as delivery of the larger design-only specimens.
3. Preserve qualified guarded recursive matching, contextual case patterns and
   expressions, and joint-irrefutable/early-exit declarations when adding constructor
   function values. Keep selected cleanup
   order and actual retry loans intact. Fixed operator traits, `@equal`, advanced
   abstraction, and borrowing follow only after their witnesses are admitted.

Prioritize the CPU acquisition/call/cleanup track: extend generic resource
publication, retained-result validity and ordinary helper composition from a
concrete missing public fact and its program. Use the
[current recovery bounds](language.md#references-and-function-origins) and
[evidence catalog](conformance.md#coverage-and-evidence-navigation) to preserve
qualified routes without repeating their status here. Complete general
resource-bearing envelopes and retained completion only through their actual
missing dependencies. The later
[parallel/device compatibility checks](design-witnesses.md#parallel-and-device-boundary-compatibility)
identify no required CPU-core rewrite; GPU implementation is not a prerequisite for
this work. Revisit an affected core contract immediately if a concrete boundary
witness contradicts it, rather than deferring that conflict to a future backend.

The tracks overlap; the numbered sections below group work rather than require
finishing every item in one section before starting another. Select a bounded slice
from an accepted source contract and its observable outcomes, then identify the
missing checker, library, or surface prerequisites. If a witness is design-only,
its unsupported syntax is not evidence against its semantics; qualification must
wait for or include that prerequisite.

Broad gap labels are not standalone implementation specifications. For example,
interface-only DATA means descriptor validity established through public contracts
rather than stronger private-body facts. For each use, identify the missing public
fact, its producer and consumer, and the program that needs it. Existing finite
routes, hidden writes, and future trait/callable operations can have different
prerequisites; neither blanket deferral nor a new proof representation follows from
the label alone.

### First-delivery admission

The first complete delivery is the ownership/data/abstraction core, not the full
eventual surface. Staging here is delivery order, not deletion: [core
design](core-design.md) remains the eventual-meaning owner.

| Admit to the first delivery | Later delivery after its prerequisites are qualified |
|---|---|
| Ownership, explicit references, loans, unknown-T destruction/replacement, Drop publication | Broader recursive shapes beyond admitted matching |
| `@copy`, `@must_use`, unused-value warning | Operator traits, compound assignment and closed `@equal`/`@debug` derivation |
| Generic functions/data/inherent implementations | Declared generic defaults and broad origin elision |
| Basic coherent traits, associated types, ordinary projection/equality, Iterator/IntoIterator and the minimal std.io.Write contract | Quantified associated-family equalities and more general projection |
| Bounded origin-indexed families and declared domains needed by the generic filtering lender | Additional higher-ranked callable domains and explicit `Env` lending contracts beyond admitted witnesses |
| Function pointers, explicit-capture closures with shared/exclusive/consuming invocation, local contextual typing, explicit use-fn tail composition and fresh invocation borrows | Additional callable forms beyond the resource and adapter witnesses |
| Return-position `opaque Trait` for returned predicates/adapters, including trait-method result families and actual dependency contracts | Opaque fields/aliases, associated-type opacity and return-type projection notation |
| Base value/reference matching, bool/integer literals and ranges, constructors, writable binding leaves, wildcards, whole bindings, contextual enum cases, early-exit declarations and lexical Result recovery | Additional convenience syntax without a complete-program witness |
| Stable callable labels, named arguments, and explicit argument-slot pipes under ordinary call preparation/cleanup | Additional named-argument or pipeline mechanisms |

These are dependency-closed goals, not independent syntax checkboxes. IntoIterator
needs ordinary associated equality; reusable callbacks need fresh invocation borrows;
resource completion needs consuming invocation; and returned anonymous predicates or
adapters need opacity. The generic lender remains a qualification gate even though
more advanced family facilities are staged. Pipes select one eager call argument
with an explicit marker and add a specified preparation order, not another ownership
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
2. First remove repeated invariant work: cache unchanged compiled runtime artifacts.
   Key reuse by runtime content, resolved toolchain/target, and flags; retain matching
   native library requirements with the cached artifacts. Publish atomically, handle
   concurrent builders, and reject stale or incomplete entries. Cache misses retain
   the normal build route and semantics; there is no execution fallback or public
   cache-format commitment.
3. Evaluate a faster development optimization level and suitable debug information
   separately from optimized builds. Preserve identical source rules, checked
   arithmetic, bounds, and cleanup. Keep useful backtraces and make full debugging
   available; choose defaults from measured workflows, not smallest artifacts alone.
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
constant-shadowing bindings and irrefutable conditional heads without changing
pattern meaning or ordinary shadowing acceptance. The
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
it, before widening the affected slice. Existing field-publication and
Result-based Pool/Lease qualification is cataloged in
[conformance](conformance.md#coverage-and-evidence-navigation). The current-spelling
Option-based Pool/Lease now also runs with ordinary borrowing getters, consuming
unwrap, ready Drop return, recheckout and empty-pool detachment. The accepted eager
assert and fatal unwrap use a defined trap, not a fabricated failure value. This does
not qualify the full streaming pipeline or repeated opaque family effects.

## 2. Complete acquisition, calls, and cleanup together

The [current acquisition/call rules](language.md#types-and-access) and
[finite borrowing boundary](language.md#references-and-function-origins) are the
migration foundation. [Conformance](conformance.md#coverage-and-evidence-navigation)
owns their qualified source/native cases; that evidence does not complete interface-only DATA,
the full hidden-effect boundary, general repeated/exclusive publication, or the
remaining matching slices.

Preserve owning headers, explicit ordinary references, and checked acquisition plans
while completing callable and modular invocation. Keep frozen addresses, whole-boundary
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
and held-result checks against remaining cleanup. Preserve pre-arm match-head cleanup,
pre-branch bool-condition cleanup, and per-operand logical cleanup while completing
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

| Earlier construct | Semantic migration |
|---|---|
| Unmarked affine `x: T` reads | Choose `x: ref T`, a borrowed view by value, or genuine owned T from intent |
| Caller-dependent `mut x: T` | Choose a fixed `mut x: T` target binding (normalized input mut T, explicit mut call argument), descriptor value `x: mut T`, or owned `var x: T` from intent; identical text does not preserve the retired protocol |
| `move x: T` / `move mut x: T` | Owned `x: T` / locally writable `var x: T` |
| General `move value` expression | Ordinary value position; acquisition is implicit. Current examples still spell it, so removal waits for their migration |
| Earlier automatic free-function reference adjustment | Borrow non-reference owners and form exclusive children explicitly; use the accepted bounded inspection for existing references at known shared/scalar inputs, not the retired caller-dependent mode protocol |
| Default read match | `match ref value` or `match mut value`; value match now acquires |
| Structural nominal Copy / no_copy proposal | Affine default; mark intended structural Copy declarations positively |
| Lexically retained resource | Keep a named `_guard`; wildcards and remainders now release immediately |
| u64 resident length/index/capacity | int; preserve fixed widths for file/wire/domain quantities |
| Private direct-call authority facts | Ordinary interface guarantees; do not leak target-specific permissions |
| Callable-only opaque types | General opaque return machinery with explicit dependency contracts |
| Suspended local/aggregate/capture transport | Require the acquired value's promised access everywhere |
| Storage-only initialized exchange | Check full target readiness at activation; preserve origin invariance |
| Copy-else-shared inferred capture | Shared structural-place captures; `[x]`/`[var x]` explicitly acquire whole-binding owned storage |
| Capture `[move x]` / `[move var x]` | `[x]` / `[var x]`; `consume fn` means consuming invocation only |
| Explicit-only consuming literals and `mut fn` literal prefixes | Plain `fn` infers shared/exclusive/owning environment access from checked capture demands; bounds still publish their invocation contract. Explicit `consume fn` forces owning cleanup even for a read-only body; capture ownership and slot writability remain explicit |
| Value `Slice`/`SliceMut` descriptors | Shared/exclusive references to one referent type `Slice[T]`; ordinary get_mut/split_at_mut, no consuming aliases |
| Container `at`/`set` methods | Checked indexing and indexed assignment; preserve method-call effects explicitly when RHS-first replacement changes their order |

Migrate the standard library, examples, diagnostics, and tests with each change.
Do not retain aliases, dual modes, runtime fallbacks, or permanently tolerated old
syntax. Intermediate committed slices must remain honest, runnable subsets; revise
the implemented reference at the same time. Documentation alone does not deliver
a source/native change.

## 3. Complete ordinary abstraction and borrowing

Complete parameterized implementation bounds, coherent traits, ordinary associated
types, and origin-indexed families with recursive finite layouts. Check
bodies once with rigid parameters. Complete omitted literal origins from independently
expected callable interfaces before declaration defaults; annotations must preserve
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
public dependency/variance properties, always-shared inferred structural-place
captures, explicit owned/writable/shared/exclusive entries and owned initializers
with an optional shared remainder, inferred shared/exclusive/owning literal receivers,
explicit public callable bounds and optional forced consuming cleanup, first-order
origin binders, full-domain interface adaptation,
and no hidden heap promotion. Lower selected capture places from the checked
program and qualify the [capture/helper boundary witnesses](design-witnesses.md#shared-capture-places-and-helper-boundaries),
not private callee-body precision. Receiver lending uses actual environment storage.
General opaque returns and associated type equalities must support ordinary library
adapters, not just closures with fixed scalar signatures. Include the
[trait factory library and imported consumer](specimens/closures/README.md#trait-factories):
default-method result families retain method arguments/domains, explicit implementation
output refinements remain public, and generic clients use only requirement guarantees.
Named associated outputs remain available for extra downstream bounds; anonymous
method outputs do not imply broader associated-type opacity.

Build on the qualified tuple, splitting, optional lookup, mutable cursor and nested
displacement routes without treating them as delivery of Iterator traits, for-loop
syntax or general opaque-family lending/publication. Their exact admitted shapes
belong to the [current reference](language.md), with source-specific routes in
[conformance](conformance.md#coverage-and-evidence-navigation). Preserve actual
slot leases, suspended parents, backing owners and eager argument cleanup while
adding adapters and consuming callbacks. Complete general trait implementation
signature inheritance separately: an omitted implementation result inherits the
selected requirement, not the ordinary declaration-fixed void default.
Add named variant payloads, Array[T,N], bounded const expressions,
fixed operator traits, the remaining indexing APIs, and library-based for loops in
their dependency order.
`@equal` joins the fixed equality surface with its closed structural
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
Bytes.try_extend_from_slice and Bytes.try_push now provide standard bulk append and
fallible insertion in ordinary source; the generic List/Slice forms follow alias
migration. Fallible growth covers payload plus metadata and packages failure without
allocation.

Implement explicit writers and buffered/scoped completion APIs. Qualify nested
acceptance accounting, repeated flush after an inner flush failure, success-value
cleanup when finish fails, and target-correct released-versus-retryable handles.
The [text report](specimens/text-records/README.md#resumable-text-delivery) also
requires retry at an interior-scalar byte cursor without Text slicing, replacement,
rerendering or losing the continuing buffer's accepted bytes.
The separate [retained-result policy](specimens/streaming-pipeline/retained.vro)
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

These extensions are outside the chosen CPU baseline. The directions/probes below
constrain a future adoption decision; they are not unresolved core source forms.

| Boundary | Direction / probe before inclusion | Not a prerequisite now |
|---|---|---|
| Custom allocation | Owner-carried matching policy, hosted default, generic allocator/storage parameter; exercise one custom allocator before freezing its API | Allocator parameter in every function |
| Foreign embedding | Small explicit C import/export, layout, lifetime, allocator pairing, callbacks, no-unwind and FP environment policy | Native-language package imports or stable Vero ABI |
| Freestanding | Fixed-size storage, explicit entry/linking, uninitialized/raw/volatile boundary, runtime dependency audit | Complete OS standard library |
| Concurrency | One queue/resource handoff with transfer/sharing and cancellation semantics | Universal scheduler, actors, async syntax |
| External/GPU access | Qualify [ordinary-code composition and completion](#ordinary-code-gpu-authoring) before freezing affected interfaces; retain actual storage until quiescence even if a user handle is discarded | All backends at once; a universal tensor/shape/scheduling language |
| Dynamic erasure | Explicit borrowed versus owning storage, object validity and dispatch compatibility | Implicit boxing or unrestricted family erasure |
| Editor/package tooling | Shared syntax/checked facts, deterministic no-user-code checking | Persistent semantic platform or self-hosting |

Safe references need a documented operational memory model before aggressive
aliasing assumptions or public unsafe APIs: provenance, initialization, alignment,
interior mutation, and foreign access cannot be inferred from mut spelling alone.
Keep solver/proof tools optional; source safety cannot rely on an unqualified solver.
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

The [authoring goal](constitution.md#source-and-abstraction) is ordinary functions,
structured data, generics and helper composition, with routine hardware mechanics
handled where safe. Broad hardware intent does not require simultaneous backend
delivery or lowest-common-denominator semantics. No GPU source model, scheduler,
capability syntax, or backend is selected by that goal.

Before stabilizing parallel/device interfaces, compare complete programs for
map/reduction, stencils or simulation, structured-data processing, and irregular
work. The [boundary witnesses](design-witnesses.md#parallel-and-device-boundary-compatibility)
check the shared core: public generic/callback requirements, actual disjoint access,
capture and consuming-environment cleanup, reduction/error ordering, and owned or
scoped external-storage retention. Address-space/layout and numeric capabilities
must not silently change ordinary source permissions or strict arithmetic.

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
