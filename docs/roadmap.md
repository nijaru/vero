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

Core records the selected contracts. Use the [language-design review](#language-design-review)
to reconcile them as a cohesive language. Build and refine complete examples of
the proposed language now, without waiting for compiler support. Do not start
implementation of the affected design until the source reads well in practice
and the interacting contracts are settled. Qualify the selected contract, not
competing spellings. Keep runnable examples
truthful; design-only programs are neither implementation claims nor a soundness
proof. Disposable prototypes can answer a named
design question without becoming compiler features or permanent tests.

### Language-design review

The [design skill](../.agents/skills/language-contracts/SKILL.md) owns the review
method. The examples below stress current contracts; they are not the starting
point for every review or a definition of the projects Vero should serve:

- **Ordinary hosted code:** load, summarize and deliver a report. Compare a loop
  with a [fold over the same data](specimens/numeric-report/application/README.md#loop-and-fold-over-the-same-report);
  keep the same failure priority, actual surviving owners and visible costs. Extract a policy or split a module without
  requiring private-body knowledge.
- **Systems control:** use the row store and streaming pipeline to preserve backing
  storage, return refused owners and retry only unfinished work. Add a fixed-buffer
  parser design probe when the existing examples cannot distinguish caller-supplied
  storage from a hidden hosted dependency. The [page parser](specimens/fixed-page/README.md)
  decodes a fixed-width header from a caller-owned page and returns a borrowed
  payload or a precise error, without a heap or host I/O. Then separate byte decoding from page ownership across modules.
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
| Value acquisition, reference access, origins, captures and cleanup ([Core 2–3](spec/02-ownership-and-borrowing.md), [7–8](spec/06-callables-and-erasure.md)) | [Closures](specimens/closures/README.md), [row store](specimens/row-store/README.md) and [pipeline](specimens/streaming-pipeline/README.md): helper extraction, added annotations, stored/returned callbacks and retained descriptors | Rust/Swift/Hylo access and capture, C++ shallow const and RAII, ATS/Pony ownership/capability alternatives |
| Data, containers, shared identity and text ([Core 4](spec/03-data-and-containers.md), [10](spec/07-numerics-and-text.md#bytes-and-validated-utf-8-text)) | [Text report](specimens/text-records/README.md): generated-text reuse, failed reload, small retained ranges and actual-owner recovery; row-store growth and interior guards | Swift COW, OCaml/Lean persistent values, Go shared storage, Rust/C++ affine containers, Zig allocators |
| Patterns, control, failures and completion ([Core 5](spec/04-control-and-errors.md#matching-patterns-and-early-exits), [8](spec/04-control-and-errors.md#cleanup-non-publishing-drop-and-explicit-completion), [11](spec/04-control-and-errors.md#result-first-error-handling)) | [Loader](specimens/error-composition/README.md) and pipeline: add a failure after progress, retain a successful value, retry only completion and abandon a resource | OCaml/Haskell results and scopes, Koka/Effekt control, Go/Zig cleanup, Swift typed errors, Rust RAII |
| Generics, inference, traits, callable/default contracts and opaque families ([Core 6](spec/05-generics-and-traits.md), [7](spec/06-callables-and-erasure.md)) | [Report application](specimens/numeric-report/application/README.md) and [algorithms](specimens/stdlib/README.md): two helper layers, runtime policy selection, independently authored modules, stored producer results and lending | OCaml modules/functions, Rust/Swift traits and opacity, Go interfaces, C++ specialization, Mojo/Julia staging |
| Numerics, layout, indexing and static computation ([Core 9](spec/07-numerics-and-text.md#defined-numerics), [operator contracts](spec/05-generics-and-traits.md#fixed-operator-traits-and-scalar-const-fn)) | [Numeric report](specimens/numeric-report/README.md): mixed widths, failure before commit, generic operators and a reused runtime/layout computation | Ada checked numerics, Zig comptime, Rust explicit widths, Julia promotion and specialization |
| Source organization, lookup and public interfaces ([Core 1](spec/01-syntax-and-modules.md), [12](spec/09-representation-and-tooling.md#checked-interface-inspection-vero-inspect)) | Split and rename the existing multi-module application; forward its API without changing identity, defaults or exposed guarantees | OCaml signatures, Go packages, Rust imports, Swift modules, Gleam aliases |
| External execution, operational restrictions and tool boundaries ([Core 12](spec/09-representation-and-tooling.md), [later boundaries](#5-reconsider-excluded-extensions-only-at-their-boundaries)) | Existing boundary witnesses: empty work with effectful cleanup, retained foreign/task access, cancellation before quiescence and host/device helper reuse | Koka effects, Erlang/Pony transfer, Futhark/Slang capabilities, C/Swift foreign boundaries |

The selected contracts need qualification beyond this set of programs. These
controls should have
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
The [comparison corpus](../comparisons/README.md#select-reference-models) owns
evidence navigation.

### Generic code across library boundaries

Compare the project-level consequences of [Rust's native specialization](https://rustc-dev-guide.rust-lang.org/backend/monomorph.html),
[Go 1.18's shape sharing and dictionaries](https://go.googlesource.com/proposal/+/29340ddf434b1f9e2d5c4df805d27f76ed1f203f/design/generics-implementation-dictionaries-go1.18.md),
and [Swift's explicit exposure of bodies for client optimization](https://www.swift.org/blog/library-evolution/index.html).
Vero's finite native instance graph does not require one body per type or imply a
stable binary interface. Evaluate an independently authored generic library with
many downstream uses, only a few hot: compare edit/build cost, binary size, hot
code quality, and what changing the library forces clients to rebuild. Keep
source checking and public ownership guarantees independent of the choice to
specialize or share code. Do not impose either a mandatory indirect-call cost or
cross-package body exposure from the shape of a generic declaration alone.

### Readiness and qualification focus

The corrected core contracts take precedence over older compiler behavior: migrate
call/pipe and immediate construction preparation together, guard-once selection with its retained
loans, uniform result-origin elision, and successful-catch expression regions with
failure-only checkpoint cleanup. The connected witnesses and specimens own exact
outcomes. Container conveniences compose existing split/exchange/extraction rules;
this design reconciliation itself advances no implementation or platform checkpoint.

Direct free-function and inherent calls can omit checked scalar and static-view
literals; a pointer still requires every argument. The CSV report uses a scalar
default for count mode and an explicit column for sum mode. Its diagnostics default
to record positions and supply a text override for byte offsets. Inherent dot
calls keep normal receiver preparation. Concrete trait calls use the selected
requirement's defaults. The CSV diagnostic helper uses qualified `std.io.Write`
calls on `Stderr`. Both standard writers and user-defined nominal sinks can
implement the minimal trait, with their own error types and no flush requirement.
The bounded hosted report now uses exact byte and decimal writes through a
borrowed `Write` sink. The design's named stdout and explicit-writer entry
points still need the remaining standard `Display` implementations, generic
`Write` adaptation, formatting packs and a single helper that forwards both
an opaque mutable policy and an opaque writer. The
continuing borrowed policy is tested separately from the acquiring and
fold-based variants.

Extend [row-step forwarding](design-witnesses.md#fallible-collection-ownership)
into the owned fold before qualifying lending collection. The owned fold needs
ordinary traits, associated types, callables and loop control; lending adds
origin-indexed item families and retained-candidate loans. Keep actual refused
owner retry and abandonment as acceptance controls. The
[conformance catalog](conformance.md#coverage-and-evidence-navigation) records which
imported callback, replacement, supplier and owned-cursor routes already run.

TextBuilder growth and freeze have hosted and recoverable forms. The builder
can duplicate a generated range by byte offset without rerunning its formatter.
Immutable Text provides view copy and compaction with either failure policy,
static-backed construction, owning ranges and explicit sharing. Only a unique
full-span managed owner recovers the original buffer. Bytes remains distinct
from List[u8]. List reservation, insertion, and bulk append also have hosted
and recoverable forms. Bytes growth, trait-based `Clone`, and interpolation
remain separate work.

The [parsed reload reduction](conformance.md#coverage-and-evidence-navigation)
qualifies staged publication, syntax refusal and retry, and immediate recovery
with one compact cache. Its indexed lookup remains in place. The same module's
[row cursor](../tests/fixtures/text/parsed_reload/row_cursor.vro) uses a checked
`Iterator` implementation with a document-backed associated item. Explicit `next`
calls retain two rows after cursor cleanup, both inline and through a concrete
helper. Either retained row still blocks document replacement. The
[owned cursor](../tests/fixtures/traits/once/main.vro) qualifies a type-parameterized
implementation and a generic helper with a known nominal receiver. The item
comes from a slot and can outlive that cursor with its own loan and Drop.

A bounded function can forward an `I` or a supplied [`I.Item` owner](../tests/fixtures/traits/projection/main.vro).
The checked program retains the nominal implementation and method identities.
An explicit type argument or a separate typed operand fixes `I` before checking
its projected arguments. The same two cursors now run through
`pull[I: Iterator](cursor: mut I) -> Option[I.Item]`. A helper can return one
whole bound outcome unchanged or return `None` without advancing. The caller
accounts for both transitions; it does not treat a freshly yielded row as an
incoming whole owner or assume that the cursor advanced.

Explicit nominal `IntoIterator` implementations now check
`type Iter: Iterator[Item = Self.Item]`. An owning seed and a borrowed
document selection both convert to cursors without erasing the item's
ownership or origin. Both use the `std.iter` protocol and the same consuming
helper, `adapt[I: IntoIterator](source: I) -> I.Iter`. The same cursors can
pass through `step[I: IntoIterator](cursor: mut I.Iter) -> Option[I.Item]`.
The checked equality preserves the actual item type, including its origins.
`for ... in` now uses those nominal conversions directly, including owned item
cleanup and a row that can return while retaining its document loan.
Slice references use the same protocol directly. The [grayscale analyzer](../examples/pgm-inspect/README.md)
walks its histogram through a shared slice. The [mutable row reduction](../tests/fixtures/traits/mutable_elements.vro)
steps an exclusive slice, keeps disjoint writable references after cursor cleanup,
and removes an actual row after its loans end. It uses ordinary split and
replacement, not an iterator-specific effect. The
[pool drain](../examples/resources/explicit_pool.vro) now consumes an actual
`List[T]` in order and releases each lease explicitly. Early loop exit drops
only the unvisited suffix; a transferred row retains its own loans. Known
cursors now use the standard blanket `IntoIterator` implementation; ByteMap
no longer writes an identity adapter. `for item in mut cursor` now borrows a
known cursor so the caller can resume after an early exit. Loops over a type
known only by a trait bound remain separate work. The full driver still needs
declaration-owned type defaults, observer callables and resumable output.

`Result.map_err` can forward a generic success payload while a fixed-origin function
pointer maps a concrete error, including a single-payload enum constructor selected
from the caller’s error type. The concrete Err projection retains its storage
identity for a nested borrowing owner with Drop. Applied constructor pointers
can form for inputs and outputs that carry one opaque owner at a time, including
nested error cases. An independent borrow-free `Bytes` field can travel with
that owner. A direct relay can invoke these pointers at a concrete boundary. A generic direct
call or `.map_err(.Limit)` can transfer the actual error through a directly
formed constructor or an immutable local retaining that proof. A local `if`
may choose among fully known constructors with the same applied type. Generic
forwarding helpers with the checked relay shape can pass an unrestricted pointer
through another verified error relay to a concrete caller. General opaque
callback effects outside that boundary still need a representation that does not
treat the callback result as an incoming owner. Closure arguments and declaration-owned constructor binders
remain separate dependencies.

Preserve everything the public callable interface lets a result carry. An
indirect target can return an input, borrow from a separate argument, or
destroy the input and construct a fresh owner. Type equality and selection of
a concrete target do not prove which happened. Qualify ordinary unrestricted
forwarding before considering stronger promises about returned owners; add
one only if a real caller needs it.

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
| Broader reference transparency | The [unified reference and reborrowing contract](spec/02-ownership-and-borrowing.md) and [named disjoint regions](spec/02-ownership-and-borrowing.md#named-disjoint-regions-partial-self-borrowing) are now the baseline. The [histogram, map counter, and descriptor-edit comparison](specimens/stdlib/README.md#borrowed-scalars-and-descriptor-edits) retains explicit whole-referent selection. Reopen operator shorthand only for recurring cost beyond those controls, and preserve descriptor transport, operator identity, and acquisition order. |
| Local type notation | Compare explicit operand annotations, named generics and anonymous bounded parameters through real numeric and callback helpers. Suffixes and expression match arms are already selected; they do not decide every ascription surface. |
| Overloads | Establish public candidate formation, inference/literal interactions, ambiguity and callable-item identity on complete APIs before adoption. No borrow-failure retry, hidden clone or private-body selection. The baseline still has no overloads. |
| Rich format specifications | Default owned Display interpolation and [typed padded hex](spec/07-numerics-and-text.md#text-presentation-and-exact-output) are selected. The [aligned tag report](../comparisons/probes/fields/README.md) can stage one bounded ASCII field without a DSL or replaying `Display`. Revisit for repeated whole-field formatting that needs a different size or width policy, such as unbounded labels or Unicode columns. Preserve evaluation, writer errors, and the choice of storage. |
| Bounded-stack recursion | Compare an affine accumulator in a streamed parser written as a loop and as direct or mutually recursive state steps. Count explicit state plumbing and distinguish optional optimization from a guaranteed tail transfer; neither may silently move cleanup earlier or allow a caller-frame borrow to escape. No bounded-stack call syntax is selected. |
| Scoped resumable control / stackless async | Structured concurrency (`scope`/`spawn`) and explicit device submission cover parallelism without function coloring. Evaluate stackless suspension or one-shot handlers only against concrete many-task I/O workloads, preserving suspended loans, ordered abandonment, and quiescence. [Assessment](../comparisons/contracts.md#effects-failure-control-and-suspension). |

The [reference map](../comparisons/README.md#select-reference-models) selects
countermodels; [comparative findings](../comparisons/contracts.md) own evidence and
its limits. Adopted semantics stay in Core. Storage/staging and later boundary probes
retain their existing owners.

### Storage and staging questions

These are qualification targets, not alternative core contracts. The
[storage and staging comparison](../comparisons/contracts.md#storage-staging-and-optimization-review)
owns the outside evidence.

- **Persistent data:** qualify explicit sharing through failed reload, retained
  versions and actual-owner refusal. Compare compact copies, ranges that keep
  the whole backing alive, and whole versions using the
  [reload/cache controls](../comparisons/contracts.md#native-reloadcache-controls).
  Measure retain traffic and destruction depth as well as copying and allocation.
  The [acquisition and capture controls](../comparisons/contracts.md#snapshot-acquisition-through-helpers-and-captures)
  distinguish repeated borrowing from creating an independent claim; preserve
  source-release and reservation timing. Consider regions or copy-on-write only
  for a concrete unmet retention or cost need.
- **Static computation:** use the [constant evaluation witnesses](design-witnesses.md#reusable-constant-calculations)
  to qualify the same computation through checked dependency artifacts, storage
  layout and runtime calls.
- **Optimization:** exercise elimination and later materialization of storage
  with observable cleanup and deterministic refusal intact. The
  [core contract](spec/09-representation-and-tooling.md#operational-aliasing-and-optimization-boundaries) owns
  which allocation failures are contingent and what lowering must preserve.

### Qualification paths through existing programs

The [program map](README.md#contract-topics-and-combined-programs) owns topic-to-source
navigation. Specimen guides own exact complete-program outcomes;
[witnesses](design-witnesses.md) retain distinct controls and cross-contract obligations.
Prefer those programs to a parallel demo collection or another review procedure.
The [current reference](language.md) owns support, and [conformance](conformance.md#coverage-and-evidence-navigation)
owns exact source/route evidence.

#### Example priorities

1. **Search and sort.** Start with the [ordinary caller](specimens/stdlib/README.md#start-with-ordinary-sort-and-search)
   and extend the [runnable sort](../examples/basics/sort.vro) from a concrete
   error and function pointer to arbitrary comparator errors and retained state.
   A shared sortedness check now propagates a [generic comparator error](language.md#function-values)
   past the row scope without retaining either fresh row address. Mutable
   insertion sort uses the same generic error and invalidates stale index
   information while preserving the continuing shared descriptor population.
   The borrowed-refusal retry and indexed removal controls cover actual
   affine owners. The [recursive quicksort fixture](../tests/fixtures/collections/recursive_quicksort.vro)
   partitions and sorts affine rows using exclusive split slices. That route
   supports a shared observer pointer and a loan-free result, not general
   recursive family publication or stateful callbacks. Extend the sort paths to
   wider exclusive descriptor storage and stateful callbacks without exposing
   the split or exchange inside `Slice.swap`. The [job queue](../examples/job-queue/README.md)
   keeps the selected borrowed key with the sorted view so a later search
   can't choose a different order. It qualifies byte-view projections on
   owned rows. The [generic refactor](specimens/stdlib/README.md#generalize-the-projection-not-the-keys-lifetime)
   separates key validity from the short query's origin; qualification needs
   the generic outlives proof at each projected element borrow.
2. **Records application.** Combine the [everyday report](specimens/numeric-report/application/README.md)
   with the [text index](specimens/text-records/README.md) to load, validate, query,
   reload and report. Compare borrowed results with retained snapshots through
   helper extraction and policy substitution. Reuse the parser and keep policy
   construction, invocation and output completion separate. The
   [policy comparisons](../comparisons/probes/policies/README.md) do not select
   an erasure API.
3. **Incremental image inspection.** The [streaming P5 CLI](../examples/pgm-inspect/README.md#read-p5-in-chunks)
   separates the scanner from the refill buffer it borrows per call. The same
   [stdin adapter](../examples/pgm-inspect/README.md#compare-consecutive-captures)
   serves exact-image and successive-image callers, without lending the buffer
   to either. A generic reader or broader PGM support is not needed for these callers.
4. **Fixed-topology graph traversal.** The [route query](../examples/route-query/README.md)
   loads a cyclic directed network and uses breadth-first search to return
   an owned path across a named helper. Node IDs keep cycles and shared
   destinations independent of reference lifetimes; the path survives a
   second search and topology replacement. The [bike-trip extension](../examples/route-query/README.md#move-a-bike-between-stops)
   mutates separate fleet state through two checked element borrows. The dock
   transfer does not need the topology or indices, and the retained path does
   not hold up the next trip. Revisit reference-based graphs when a caller
   needs richer identity or navigation.

Keep the everyday paths small; use the existing pipeline, closure and registry
specimens for deeper pressure. Update design specimens with the contract and
runnable examples with the compiler. A documentation or source-graph check does
not qualify an executable route.

| Required flow | Dependencies to qualify together |
|---|---|
| Shared search → mutable sort | Generic slices and indexed shared borrowing, comparator function values, then exclusive splitting, initialized exchange and stateful/fallible callbacks |
| Owned fold → collection continuation | Coherent traits and Iterator, callable bounds, actual advanced iterator/state/error, fallible insertion preserving the uninserted owner and accepted prefix |
| Returning filter → lending collection | Origin-indexed item families, full-domain predicates, real source/storage loans, candidate-preserving errors and readiness after actual cleanup |
| Callback/resource completion | Value-capture construction, shared/exclusive/consuming invocation, ordered skipped-callback cleanup, actual held U and output suffix through completion-only retry |
| Fixed-result cache → opaque factory | Qualify ordinary explicit `F` storage and forwarding first, then an opaque factory with declared result and guarded public Copy. Preserve construction-before-policy, policy-before-replacement and actual cleanup ordering |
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

#### Hosted report: qualify the plain route before retry

The [runnable hosted report](../examples/text-records/README.md) combines
bounded loading, a continuing policy over validated rows and staged exact
`Write` output. The CLI uses stdout; the separate `Write`-only test accepts a
partial prefix and returns the sink's actual error without retry or flush.
The [design report](specimens/numeric-report/application/output.vro) still
needs `print_to` and joint policy-and-writer forwarding for its generic entry.
The [text-to-byte control](../comparisons/probes/text-write/README.md) checks
one `Display` relayed to a concrete writer. The ordinary generic wrapper
attempt is blocked by guarded associated errors and forwarding through a
stored exclusive writer loan; pack syntax alone does not address either gap.

The [delivery test](../examples/text-records/tests/delivery/main.vro) formats
once and sends the retained bytes through `std.io.ProgressWrite`. The extracted
buffered writer has a separate downstream cursor: explicit `flush` retries the
drain without re-offering accepted report bytes, and abandonment does not drain.
It uses in-memory ports, not host file completion. The generic nested writer,
inline encoding, `std.io.Output`, and scoped completion remain unqualified.
Origin-indexed lending, runtime dispatch, owned-file close policy and accelerator
work are not prerequisites for the bounded report.

### First-delivery admission

The first usable delivery lets an author build, test, and change a small project
without working around unfinished ownership or error semantics. Prioritize modules,
ordinary data and control flow, safe ownership and borrowing, deterministic cleanup,
and enough generics, traits, closures, collections, text, and I/O to build reusable
libraries. Keep source builds reproducible with local dependencies before adding a
registry. [Core design](core-design.md) still owns the intended language.

The left column identifies work to qualify for the ownership/data/abstraction core,
not a checklist for the first usable delivery. Bring advanced families, opaque
results, and other extensions into that delivery only when a project demonstrates a
need the ordinary core cannot meet well. Evaluate their language contracts early
without making their implementation a milestone dependency by default.

| Core qualification routes | Beyond those routes |
|---|---|
| Ownership, unified `ref T`/`mut T`, call-site exclusive reborrowing, named disjoint `region`s, unknown-T destruction/replacement, non-publishing `Drop` | Broader recursive shapes beyond admitted matching |
| Closed `@derive(Copy, Clone, Equal, Order, Hash, Debug)`, `@must_use`, unused-value warning | User-defined macros or custom derive plugins |
| Hosted abort-on-OOM conveniences (`push`, `Box.new`, `Text.from_view`, `f"..."`) paired with owner-preserving `try_*` and `TryClone` | Custom allocator/arena owner parameters |
| Generic functions/data/inherent implementations, coherent traits, associated types, origin-indexed families (`Lender`, `Handler.Error`), `Iterator`/`IntoIterator`, `std.io.Write` | Type/const-indexed associated families and applied invocation-result reflection (deferred/trimmed) |
| Function pointers, closures with inferred/explicit capture control, `opaque[...] Trait` with guarded bounds, first-class `dyn Trait` and erased callables | Trait-to-trait upcasting and downcasting |
| Base value/reference matching, ranges, contextual `.Case`, early-exit `let ... else`, `?` (`Try`/`FromResidual`), lexical `catch`, named args, explicit-slot `\|>` pipes | Additional convenience syntax without a complete-program witness |
| Structural `Send`/`Share`, `Arc`/`Mutex`/`Atomic`, lexical `scope`/`spawn`, `portable fn`, `kernel[profile] fn`, `Buffer`/`Tensor`/`Tile`, quiescence-tracked submission | Stackless `async`, multi-backend auto-tuning, arbitrary host FFI |

Admit each dependency with the program that needs it, not as an isolated syntax
feature. The [qualification paths above](#qualification-paths-through-existing-programs)
connect associated equality to iterator conversion, fresh borrows to callback
reuse, consuming invocation to completion, and opacity to returned adapters.
Qualify the actual provider wrapper and fixed-T closures in the factory/cache
route, not just its family equations. Qualify the generic lender alongside
first-order family controls. Deliver pipes through the shared call lifecycle,
not through a separate acquisition or error mechanism.

A staged feature may move earlier when its witness becomes a prerequisite for the
current slice; record that dependency instead of silently widening the core.
In particular, int, generic slice referents, and indexed borrowing precede
exclusive lookup/splitting and ordinary mutable iteration. Section 4 qualifies the
container/alias migration; it does not postpone prerequisites needed by section 3.

Causal diagnostics and ordinary authoring checks accompany each affected slice.
Broader structured diagnostics, fix-its, and origin-elision/capture hints remain a
separate polish track unless migration exposes a concrete need. Their staging does
not defer the accepted checked-interface inspection contract and its text/JSON views.

## First qualification workload: a file parser/indexer

Keep the [runnable records parser/indexer](../examples/README.md) as the first
CPU workload. Migrate it with the compiler, preserving query, recovery and reparse
behavior. Extend it with executable ownership controls, not just isolated checker
fixtures. The [resource examples](../examples/README.md#borrowed-resources-and-owned-recovery)
cover smaller handoff and cleanup routes; passing them does not qualify the complete
design specimens. Measure the larger hooked lender's checker cost without
narrowing its public contract or inferring private resource fates.

Use the records project to walk first use from a clean source tree: format, check,
build, run, and extract the parser into a reusable library without changing behavior.
Check both the library by itself and its callers. The
[grayscale analyzer](../examples/pgm-inspect/README.md) also exercises a named
local dependency and typed errors, with binary input and a fixed histogram
instead of text queries. Use both projects for clean authoring, refactoring
and development-cost checks; their success does not establish general readiness.

For the module migration, the records acceptance case is to move `rows.vro` into
`parser/`, extract a private helper into another file in that directory, and use
`import "parser"` from both callers. Neither the import spelling nor the helper's
visibility should change when declarations move within `parser/`. Check from a
different working directory using the same explicitly supplied source root. A
caller outside `parser/` must still be unable to name the private helper. File-local
aliases must stay local, so files in the same module can use different meanings for
an alias. This route needs directory membership and a distinction between a file's
lookup scope and its module's declaration ownership; resolving a directory to a
single entry file would not exercise it. Named dependencies and re-exports can
follow the local-root route; do not guess or expand the root to resolve an import.
Qualify build membership separately from module identity. The
[source-participation comparison](../comparisons/contracts.md#source-participation-is-separate-from-module-identity)
gives the test, platform, and generated-input cases for evaluating concrete tooling
syntax against the selected membership contract. For project selection, discover
the enclosing project declaration from an explicit source target, or from the
working directory for commands without one. Allow explicit project selection and
report which declaration was used. An unrelated working directory must not change
which project owns a named source target. See the
[project-selection comparison](../comparisons/contracts.md#project-selection-without-a-root-flag-on-every-command).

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

Resolve ordinary composition at the shared boundaries before stabilizing the
dependent library APIs:

- Qualify [shared-view accessors](design-witnesses.md#shared-view-results-and-descriptor-storage)
  through helper extraction and function values. Preserve data origins and real
  storage leases without a consuming lookup API. Publish layout requirements only
  where the declaration needs them, including in reference-only generic interfaces.
- Qualify [pattern diagnostics](design-witnesses.md#pattern-binding-diagnostics)
  without changing binding or shadowing semantics.
- Qualify [bulk copying](design-witnesses.md#bulk-copying-and-reservation) and
  [reference-callable forwarding](design-witnesses.md#closures-and-opaque-adapters)
  before relying on them in library composition. Primitive member binders must
  check under their public declarations, including through function values.
- Extend [Pool/Lease and field publication evidence](conformance.md#coverage-and-evidence-navigation)
  through generic cleanup and actual retained dependencies. Do not extrapolate
  those finite routes to the full pipeline or opaque-family lending.

Treat direct exclusive argument reservation and generic Drop as separate
obligations that meet at interruption and cleanup. Diagnose composition failures
at their source: distinguish a contract conflict, a library API change and a
checker representation limit before restricting the program.

## 2. Complete acquisition, calls, and cleanup together

The [current acquisition/call rules](language.md#types-and-access) and
[finite borrowing boundary](language.md#references-and-function-origins) are the
migration foundation. [Conformance](conformance.md#coverage-and-evidence-navigation)
owns their qualified source/native cases; that evidence does not complete interface-only DATA,
the full hidden-effect boundary, general repeated/exclusive publication, or the
remaining matching slices.

Preserve owning headers, ordinary reference values, bounded shared-input plans and
checked acquisition while completing callable and modular invocation. Borrowed
parameters and single local bindings expose targets through ordinary reference
values. Borrowed leaves in patterns remain; shared-input borrowing does not supply
general operator read-through or managed-storage projection.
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
[checked-interface inspection](spec/09-representation-and-tooling.md#checked-interface-inspection-vero-inspect) contract. An invalid
program, a checker precision limit, an unsupported facility, and a toolchain failure
need different diagnoses. Make checked public contracts and derived
type properties inspectable apart from bodies, using the same checked program; do not
introduce a separate specification input or semantic checker merely to support
interface review. Its declaration/node selectors, public-versus-local fact boundary,
text/JSON views and explicit-versus-implicit binder distinctions are chosen in the
core, not decisions waiting for the future diagnostic framework. The declaration
view now covers the supported signatures, aliases, and nominal properties.
Qualify the node selector (`--at`) and the stable artifact (`--api`) separately;
add structural and operational facts as the checker starts publishing them.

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

### Uniform acquisition, disjoint regions, and non-publishing cleanup

Pairwise-disjoint named `region`s on structs ([Chapter 2](spec/02-ownership-and-borrowing.md#named-disjoint-regions-partial-self-borrowing))
solve routine partial-self borrowing without exposing private fields; ordinary
split-part factories remain available for traits and open facets. Computed/yielding
projections remain outside the baseline.

1. Preserve the shared readiness predicate across owning Copy/Move acquisition,
   completed values, installation, and initialized exchange. Keep call-site
   implicit exclusive reborrowing scoped strictly to independently known `mut T`
   call inputs (including `mut dyn Trait`), preserving reservations and explicit `move`.
2. Enforce non-publishing `Drop` ([Chapter 4](spec/04-control-and-errors.md#non-publishing-drop))
   transitively via public writable reach, retiring the complex correlated
   Drop-publication routing in the checker. Migrate `Pool`/`Lease` witnesses to
   explicit `release()` / `with_lease` + `@must_use`. The bounded buffer caller
   and the [List](../examples/resources/explicit_list.vro),
   [owned-buffer](../examples/resources/leases.vro),
   [shared-view](../examples/resources/views.vro), and
   [exclusive borrowed-buffer](../examples/resources/borrowed_leases.vro)
   collection callers now release explicitly. `List.pop` transfers an actual
   owner and separates its loans from the list's peers; when order is unknown
   it cannot narrow which backing left. Direct `List.clear` destroys the
   members in order while keeping the list's reservation; it does not reclaim
   the backing loan of an owner already extracted or refused. `remove` shifts
   later slots left, while `swap_remove` fills the gap with the last member.
   Both transfer the selected owner and check bounds before changing the list.
   The row-store's full lending and Array routes are still separate. A generic drain
   of `List[Lease[T]]` checks opaque payload cleanup on early exits. Ordinary calls preserve
   disjoint exclusive payloads across recheckout for two known members with
   closed optional slots and no hooks, including after handled fallible
   appends and forwarding the list through a single whole-owner `T -> T`
   interface. General List-to-List interfaces do not promise membership or
   order. Larger inventories and custom cleanup effects need further proof.
   Direct assignment, including aggregate and opaque slots, List insertion,
   and initialized exchange reject possible loan publication into surviving storage.
   The standalone Result and Option pool controls release explicitly. So
   do record and tuple extraction, imported recovery, shared-control, and
   diagnostic tests for borrowed, observing, mutable plain-data, and
   writable-message routes. The resource-example tests also release
   explicitly, preserving borrow-free and observing payload cleanup. Boolean,
   early-exit declaration, and match-guard timing tests observe scalar writes rather
   than publishing loans from cleanup. Field and packed-collection
   publication tests use ordinary consuming calls alongside independent
   scalar cleanup controls. Generic and hidden-descriptor tests likewise
   separate direct publication from cleanup. Named and `fnptr` calls now
   check writable reach through prepared arguments, including embedded
   exclusive descriptors. The generic choice, collection, and lending
   tests use resident pools for opaque disposal and retry: ending a lease
   releases access to the pool, not an owned item. The shared publishing Pool
   has been removed. Implicit hooks no longer transport loans into surviving
   slots, including slots hidden inside actual family arguments. The old
   destructor-specific address split is gone; genuine presence, readiness,
   dying-field cleanup and possible surviving shape effects remain checked.
   Ordinary calls still retain loans they can store. Apply the same rule to
   interior mutation and erased callables when those paths are implemented.
3. Qualify the abstract returning filter (`Lender.Item[origin a]`), preserving full
   family domains and rejected-candidate cleanup before retry.

Each delivered slice includes checking, native lowering, causal diagnostics,
the current-reference update, affected CLI paths, and required gates. The
[language specification](spec/README.md) owns meaning; this sequence chooses
implementation order, not another specification.

### Source migration is semantic, not textual

Parameters, locals and pattern bindings now name reference descriptors rather
than implicit targets. Implemented calls use
[call-only implicit exclusive reborrowing](spec/02-ownership-and-borrowing.md#borrowing-at-call-sites-and-implicit-exclusive-reborrowing)
at independently known exclusive inputs. Keep explicit `move` at those calls
where descriptor transfer is intended; future call routes must preserve that
distinction.

## 3. Complete ordinary abstraction and borrowing

Complete public Copy/Sized/outlives requirements with coherent traits,
ordinary associated types, and origin-indexed associated families. Check recursive
layouts for finiteness. Check bodies once with rigid parameters. Complete omitted literal origins
from independently expected callable interfaces before declaration defaults;
annotations must preserve
those fixed/fresh relationships. Family well-formedness and higher-ranked bounds
must use the declared invocation domain, not force borrowed values to static.
Separate source validity from the finite native instance closure reachable from
actual compilation roots. Diagnose proved unbounded expansion separately from an
implementation resource budget; accept finite permutations and resets.

Ordinary mutable slice iteration keeps disjoint items across steps by retaining
only the unvisited suffix. Deliver a buffer-reusing lender with a filtering
adapter separately: returning a candidate must retain its loan, and rejecting
it must finish its actual cleanup before reborrowing. Trait syntax without the
combined program is not lending support. Related negatives must fail for their
real reason, not merely because a construct is unimplemented.

Use the same checked call boundary for named callable records, anonymous
environments, pointers and opaque returns. Qualify capture acquisition, forwarding,
interruption and receiver lending through the
[capture/helper controls](design-witnesses.md#capture-places-and-helper-boundaries)
before relying on closure adapters. Captureless literals can already use
checked implementation types in method scope; the [sort example](../examples/basics/sort.vro)
uses a local comparator without capturing the receiver. The
[fixed-page search](../examples/fixed-page/main.vro) uses a local Copy snapshot
or an explicit shared capture to select the first matching payload. Both
return the same range as the public nominal callable refactor and keep the
original image borrowed until the last use. Capturing a shared descriptor by
value preserves its target across source-slot reassignment. A fixed enclosing
origin stays fixed at every invocation. The page scan also accepts a generic
shared predicate with a fresh input origin. It can use the closure, an ordinary
public nominal callable, or a function pointer without changing traversal or
which owner the payload borrows. A fallible predicate can return a concrete
owned refusal; the scanner records its offset so the caller can retry without
visiting earlier pages. The [line cursor](../examples/basics/line_cursor.vro)
owns a writable scalar position and holds a shared input view. Direct calls
also support an explicit exclusive capture of scalar storage; preparation can
cancel without writing it. The [range writer](../examples/basics/line_ranges.vro)
uses a local cursor inside a generic function returning the sink's associated
`W.Error`. A refusal retains the sink backing, not the input. Extend callable
bounds themselves to independent generic errors and borrowed results. The
[indentation cursor](../examples/basics/indentation.vro) now forwards private
scalar state through one exact caller slot under `mut fn`; extend this to
broader mutable effects and affine value captures. Preserve the declared call
and cleanup contracts without private callee knowledge or heap promotion.

Qualify the [trait factory and imported consumer](specimens/closures/README.md#trait-factories)
and the [factory/cache application](specimens/numeric-report/application/README.md)
as complete routes. This joins signature inheritance, opaque identity, named
result equations, guarded public Copy and actual affine input cleanup.
The [origin-family controls](design-witnesses.md#named-first-order-family-controls)
cover formation domains, origin application and finite normalization. Fixed-result
helpers use their declared output type, not reflection on applied calls. Use the
existing programs rather than expanding the corpus to qualify each feature in isolation.

Build on the qualified tuple, splitting, optional lookup, mutable cursor and nested
displacement routes without treating concrete trait calls as delivery of generic
trait-bound iteration, for-loop syntax or general opaque-family lending/publication. Their exact admitted shapes
belong to the [current reference](language.md), with source-specific routes in
[conformance](conformance.md#coverage-and-evidence-navigation). Preserve actual
slot leases, suspended parents, backing owners and eager argument cleanup while
adding adapters and consuming callbacks. Trait implementations inherit omitted
parameter types, result types, and method origin binders from the checked
requirement. Standard writers and the shared slice cursor use this shorthand
without changing their caller contracts. Extend it to later trait features
such as origin-indexed associated families when those routes are implemented.
Scalar trait-bound calls now qualify mutation of an original opaque receiver
through an exact concrete caller slot. Use the
[swapping view witness](../tests/fixtures/traits/bound_writable/swap.vro) to keep
both possible backings live without assuming unchanged fields. A bounded
generic `Write` helper composes two calls through `?` and retains the actual
associated error independently of the request. The CSV report's diagnostic
prefix takes text views and converts them to bytes inside the generic helper;
the writer need not be the first input. The whole diagnostic now uses that
generic sink, including its signed decimal position. Typed decimal writers
work with only `Write` and no heap buffer or erased dispatch. The
[manual debug formatter](../examples/basics/debug_row.vro) uses a method-local
writer binder and its associated error. The
[summary helper](../examples/basics/debug_summary.vro) calls it through a
bounded shared receiver and keeps the writer's exact refusal across a relay.
The [generic report formatter](../examples/basics/debug_list.vro) uses that
bound while iterating over a list of affine elements. Direct nominal calls
and two-input generic helpers can stream independent byte or text views,
including views stored in list elements. The [page diagnostic](../examples/fixed-page/diagnostic.vro)
uses the same bounded writer route for `TextSink` requests, with one `Display`
for streaming and `TextBuilder` and a typed hex adapter. Extend the remaining
opaque input routes without retaining the request or losing the writer's actual
error. Qualify the remaining generated and standard implementations, generic
`Write` adaptation and formatting packs with the same refusal controls.
Named variant fields now carry structured parse and shape errors in the
[CSV report](../examples/csv-report/app/main.vro). Its reporting path can bind
only the row without discarding the expected width, actual width, or column from
the error contract. The [fixed-page example](../examples/fixed-page/main.vro)
uses an inline scalar `Array[u8, 6]` and explicit slice views. It keeps the
borrowed payload across the header module boundary and reuses the original
page after the last use of that payload. Repeating scalar values initializes
inline storage from a single evaluation, including zero-length initialization.
Extend arrays to non-scalar elements, factory initialization and bounded const
expressions. Qualify fixed
operator traits, the remaining indexing APIs, and library-based for loops in
dependency order.
`@derive(Equal)` joins the fixed equality surface with its closed structural
implementation and recursive/generic requirement rules.
They do not justify arbitrary compile-time user execution or operator overloading.
Named arguments and explicit-slot pipes use the ordinary checked call lifecycle.
The piped records-listing entry point preserves parse and I/O error behavior.
The pipe controls distinguish cancellation before activation from failure after
delivery, including nested calls. New callable routes must preserve those same
preparation and cleanup rules.

## 4. Qualify useful resources, costs, and authoring

- **Containers:** move Bytes/ByteView onto generic containers without changing
  native int counts or byte/text distinctions. Migrate the remaining Bytes
  allocation spellings to the generic collection interface. Keep distinct numeric,
  bounds, uniqueness and callback failure APIs. Qualify reservation coverage and refusal through the
  [bulk-copy controls](design-witnesses.md#bulk-copying-and-reservation) and
  [owner recovery controls](design-witnesses.md#fallible-collection-ownership).
  Prefer inline metadata and measure allocation and Result ABI costs.
- **Managed storage:** qualify the full [text reload](specimens/text-records/README.md)
  beyond the staged single-cache reduction. Compaction and range retention are
  already distinguished when the caller needs immediate reuse of old storage.
  The text-specific backing does not cover general root, claim and lease transitions;
  keep those distinct in checked IR. Structural Copy is not retain/release.
- **Interior storage:** use the [guard and registry controls](design-witnesses.md#checked-interior-storage)
  to qualify Busy with an active writer child, actual owner extraction and
  reentrant cleanup. Keep guard leases and payload readiness distinct in checked
  IR; ordinary records do not gain the primitive's access policy.
- **Output:** qualify the [buffered completion controls](design-witnesses.md#buffered-completion-and-external-state),
  including released versus retryable handles, and the
  [interior-scalar byte cursor](specimens/text-records/README.md#resumable-text-delivery).
  Exercise abandonment as well as retry. Preserve the difference between
  `with_buffer`, which destroys U on failed finish, and the application policy
  that retains it. Keep readable print and size-reporting paths without adding
  implicit allocation failures to fixed callback, Display or Drop interfaces.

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

| Boundary | Remaining delivery / boundary work | Not implied by adoption |
|---|---|---|
| Custom allocation | Owner-carried matching policy, custom allocator/arena constructor parameters; exercise one custom allocator before freezing its API | Allocator parameter in every function |
| Foreign embedding | An aligned foreign-owned block buffer parsed into retained record views, then moved through a generic helper: settle initialization, alignment/provenance, owner stability, allocator lifetime and paired release. Add C layout/callback/no-unwind/FP contracts before exposing those interfaces | Native-language package imports, ordinary references to packed/MMIO storage, or stable Vero ABI |
| Freestanding | Extend the [fixed-page parser](specimens/fixed-page/README.md) to explicit entry/linking and audit runtime dependencies. Providers must not pull in unused hosted defaults. Specify raw/uninitialized/volatile access separately from initialized references | Complete OS standard library or an already usable kernel toolchain |
| Concurrency & accelerators | Qualify [Chapter 8](spec/08-concurrency-and-compute.md) (`Send`/`Share`, lexical `scope`/`spawn`, `portable fn`, `kernel[profile] fn`, `Buffer`/`Tensor`/`Tile`, quiescence-tracked submission) through the [parallel compute specimen](specimens/parallel-compute/README.md) and at least one CPU + one GPU/tensor backend | Universal auto-parallelization of arbitrary loops, stackless `async`, or performance portability without measurement |
| Editor/package tooling | Shared checked facts, rename/navigation through generated identities, a multi-module library/application test workflow, dependency identity/locking and offline resolution. `vero inspect` and `--api` artifacts are accepted in [Chapter 9](spec/09-representation-and-tooling.md) | Persistent semantic platform or self-hosting |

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
Apply [Core's verification boundary](spec/09-representation-and-tooling.md#operational-aliasing-and-optimization-boundaries)
first to the [buffer retry control](specimens/streaming-pipeline/README.md#checking-the-retry-contract),
then compare the parser's value and origin guarantees and sort's affine permutation
on refusal. Account for separately authored helpers, failure and cleanup before
selecting any proof-facing interface.

For a future computed-access proposal under the core's scope boundary, use a
transformed-value accessor, not only stored-field borrowing. Compare an owned result, callback, and
explicit guard against a yield-once projection, including post-access effects,
abandoned control flow, cleanup, and failure; writeback is not resource completion.
No projection feature is adopted by that comparison. A concrete workload benefit
and a coherent contract can justify adoption before implementation; native delivery
must represent those effects and qualify checking/frame/allocation costs rather
than import another language's access conventions piecemeal.

### Ordinary-code GPU authoring

The [authoring goal](constitution.md#source-and-abstraction) is ordinary-code reuse,
not a universal execution model. The [core contract](spec/08-concurrency-and-compute.md)
owns the rules for observable work and the four independent admission checks.
Address-space formation, concurrent memory semantics and operational restrictions
remain open; missing device syntax does not by itself invalidate a CPU contract.

Use the [parallel/device witnesses](design-witnesses.md#parallel-and-device-boundary-compatibility)
to compare a bounded bulk-operation API with other ways to express the same
map/reduction, stencil, matrix and irregular workloads. Compare actual refactors,
not just kernel syntax. Vary placement, shape admission, layout, precision and
reduction grouping. Carry rejection, cleanup and reporting through generic helper
extraction; distinguish submission refusal, execution failure and synchronization
rather than assuming every error ends external access.

Before freezing a portability interface, qualify one end-to-end backend and a
materially different target. Keep specialized schedules available without making
them prerequisites for basic programs. Report source compatibility, safe external
access and measured performance separately. Resolve concrete conflicts in the
affected contracts without blocking independent CPU work.

## Decisions deliberately outside the next core

The [core-design scope boundary](spec/README.md#summary-of-core-policies) owns excluded
facilities; section 5 above owns future directions and boundary probes. Reopen an
affected choice for a concrete counterexample, material cost or authoring need,
and reconcile it at the core owner before dependent implementation. Preserve the
goal, not a past mechanism.
