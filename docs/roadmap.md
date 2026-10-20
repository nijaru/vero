# Roadmap

The [core design](core-design.md) is the accepted value/reference redesign.
The [language reference](language.md) describes the partially migrated compiler.
This roadmap separates completion of the chosen language from replacement of that
implementation. It does not preserve superseded semantics, declare draft features
delivered, or assign release dates.

## Design priority and implementation order

Design refinement takes priority without pausing compiler implementation. Continue
migration against accepted contracts; resolve concrete semantic conflicts and
avoidable authoring friction at their contract owners before implementing the
**affected behavior**. Independent implementation and qualification can continue;
there is no project-wide design sign-off gate.

Stress complete programs through helper extraction, callback substitution,
borrowing/lending, cleanup, and failure ownership. Compare coherent whole-model
alternatives and their costs when a witness exposes friction. Keep the bounded CPU
scope rather than adding features or language ports merely to collect alternatives.
A precise specification alone does not establish a usable design. Design outcomes
do not require compiler execution; qualification follows implementation and must
not silently redefine those outcomes or claim universal ideality or a whole-language
soundness proof.

The dependency order is:

1. The test-only ownership model now shares one readiness predicate across its owned
   acquisition entry points and models bounded Pool/Lease borrowed-resource
   publication, reservations/activation, and cleanup versus held results. It does not
   model source-level patterns/captures; the compiler slice must cover those.
2. Finish acquisition, calls, and cleanup as one compiler slice, including the
   Pool/Lease borrowing-resource witness. Basic unknown-T discard, chooser, overwrite,
   and supported record/sum/List disposal now work in the whole-value subset, with
   real hidden Drop publication. Parameterized inherent impls and generic Drop are
   implemented. Supplier-backed finite variant publication and a current-syntax
   Result-based Pool/Lease round trip now have source/native coverage, including
   borrowed resources and getters. Grounded, supplier-less finite empty/error
   factories now preserve proof-bearing vacancy through whole-value wrappers.
   Whole-family collection forwarding now closes the ordinary List[T] helper gap
   for opaque, borrow-free, and Shared graphs, including generic wrapping/cleanup
   and weak writable whole-family member transport. Concrete Exclusive multiplicity,
   Element/coarse hidden descriptor effects, ungrounded
   source-less cycles, and the wider interface-only DATA boundary remain unfinished.
   The design-only Option specimen is not thereby delivered. Base consuming/reference
   matching, root and direct scalar-payload Bool/integer literal/range tests, and
   irrefutable fixed-integer range declarations/record leaves are implemented.
   Refutable record tests, recursive constructor patterns, alternatives, and guards remain.
3. Land refutable record tests and recursive constructor patterns, alternatives,
   then borrowed-binding guards. Fixed operator traits, `#[equal]`, advanced
   abstraction, and borrowing follow only after their witnesses are admitted.

### First-delivery admission

The first complete delivery is the ownership/data/abstraction core, not the full
eventual surface. Staging here is delivery order, not deletion: [core
design](core-design.md) remains the eventual-meaning owner.

| Admit to the first delivery | Later delivery after its prerequisites are qualified |
|---|---|
| Ownership, explicit references, loans, unknown-T destruction/replacement, Drop publication | Ranges, alternatives, and guards beyond base matching |
| `#[copy]`, `#[must_use]`, unused-value warning | Operator traits and `#[equal]` |
| Generic functions/data/inherent implementations | Declared generic defaults and broad origin elision |
| Basic coherent traits, associated types, ordinary projection/equality, Iterator/IntoIterator | Quantified associated-family equalities and more general projection |
| Bounded origin-indexed families and declared domains needed by the generic filtering lender | Additional higher-ranked callable domains and explicit `Env` lending contracts beyond admitted witnesses |
| Function pointers, explicit-capture closures with shared/exclusive/consuming invocation, local contextual typing and fresh invocation borrows | Additional callable forms beyond the resource and adapter witnesses |
| Return-position `impl Trait` for returned predicates/adapters, including their actual dependency contracts | Broader opaque-return positions beyond those witnesses |
| Base value/reference matching, Bool/integer literals and ranges, constructors, writable binding leaves, wildcards, whole bindings | Additional convenience syntax without a complete-program witness |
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

Diagnostics is **not** the next milestone. The 2026-10-17 diagnostics pass is complete
at `c5a14b9` (source excerpts, move/borrow origins, named fields, and clearer repairs).
Structured/JSON output, fix-its, origin-elision and capture hints, and broader authoring
qualification are deferred until the affected migration exposes a concrete need or a
dedicated later pass is justified. They do not block the ownership model.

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

## Public development readiness

Keep the repository private until a focused public-readiness pass, rather than
waiting for a finished language design. The intended public framing is an
experimental language project, not a stable release. Before changing visibility:

- Make the README design-first, with a clear prototype-support boundary and a small
  working entry point; keep design, current behavior, and comparisons easy to find.
- Verify the documented setup and commands from a clean checkout.
- Review tracked content, branches, and Git history for secrets/private material;
  confirm third-party provenance under the existing Apache-2.0 licensing.
- State the contribution scope: concrete design feedback is useful, but public
  availability implies neither compatibility nor acceptance of arbitrary features.

Visibility still requires explicit approval. No release, version bump, public API,
performance, or stability promise follows. This preparation does not replace or
block continued syntax and semantic refinement.

## First qualification workload: a file parser/indexer

Keep [examples/records](../examples/README.md) as the runnable baseline: retain
owned input and offsets, lend key/value views, query without retaining a temporary
search key, recover input, and re-parse after views end. Existing source uses the
current compiler's owning headers, explicit reference APIs, and U64 counts. Migrate
it with the compiler, not ahead of it.
Keep independently specified output/error behavior unless a deliberately reviewed
application change is required.

The first milestone remains synchronous CPU data processing, not self-hosting,
networking, packages, hardware, or all sibling projects. Small generic and lending
witnesses extend its semantic pressure without becoming additional products.

## Development feedback throughout migration

Compiler costs and authoring friction are checked alongside each semantic slice,
not postponed until the feature list is complete. Keep the current semantic order:
hidden descriptor effects and interface DATA before broadening generic publication
and lending. Basic unknown-T cleanup uses the existing caller-typed hidden-write
bound; it does not require a private body summary or complete those wider contracts.
The following implementation work can proceed without replacing that model or
the Rust frontend/MLIR/LLVM route:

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

Accepted choices are no longer open votes: owning T parameters, explicit reference
arguments, bounded receiver borrowing, positive nominal Copy, inclusive-range and
alternative patterns, borrowed-binding pattern guards, the closed `#[equal]` marker,
narrowed must-use propagation, a general unused-value warning, value/reference
matching, modular invocation/destruction, target-sized resident counts, and complete
generic ownership. Associated types, origin-indexed families,
ordinary closures, and general return-position opacity have chosen syntax and
contracts.
[Design witnesses](design-witnesses.md) expose required relationships and negatives.
The [shared-view accessors](design-witnesses.md#shared-view-results-and-descriptor-storage)
must preserve backing-data origins across Copy descriptor locals, wrappers, and
function values. Keep Array/List receiver loans and SliceMut's continuing exclusive
storage leases distinct; changing shared Slice's library signatures grants neither
temporary-owner extension nor a storage-lease escape. The
[bulk-copy witnesses](design-witnesses.md#bulk-copying-and-reservation) and
[reference-callable forwarding](design-witnesses.md#closures-and-opaque-adapters)
also precede library stabilization: ordinary generic wrappers must preserve Copy
loans, callback ownership/cleanup, and the full fresh invocation domain. Primitive
member source/count binders need checked declarations and function-value paths,
not a later specialized-body reinterpretation.

The test-only [bounded transition model](conformance.md#bounded-ownership-model)
checks one readiness predicate across modeled owned acquisitions and ready
initialized exchange, plus loan lineage, reservations, conservative cleanup, held
results, and bounded borrowed-resource publication. Conformance owns its exact scope
and exclusions; it does not check source patterns/captures or execute arbitrary hooks,
and passing it is not a source/native qualification or a soundness proof.

Finish the production acquisition/call/cleanup slice beyond its bounded finite
family and Result-based Pool/Lease coverage. Keep the small model as an independent oracle for concrete transition
risks rather than expanding it into another source checker or production evaluator.
Counterexamples can revise the core contract; source acquisition and complete
hidden-destruction effects still require compiler qualification.

Resolve representation and algorithm details against those contracts, not by
implementing ambiguous source forms and treating the output as their meaning.
In particular, direct explicit &mut argument reservation is a Vero extension that
needs its own argument/cleanup analysis. Generic Drop must have a conservative
usable-input contract before abstract callers or collections depend on it. Ordinary
borrowed-resource destruction starts with the Pool/Lease design witness; if
publishing a ready borrowed resource from Drop does not compose cheaply, revise that
contract before widening the cleanup slice. The non-generic field-publication form is
qualified by `tests/exclusive_drop.rs`: a carrier moves its ready descriptor field
into a target slot, the target retains the backing loan, and moving or mutating the
backing owner while the target survives rejects. `tests/family_variants.rs` now
qualifies a Result-based `Pool[T]`/`Lease['p,T]` through checkout, shared/exclusive
getters, detachment, borrowed-resource return, and final destruction. It also checks
backing-loan and getter-storage negatives. That current-syntax route does not execute
the Option design specimen or qualify repeated family effects.

Bracket attributes are checked rather than ignored as comments. `#[copy]` and
`#[must_use]` are supported; unknown, malformed, duplicate, or misplaced attributes
diagnose. Nominal Copy is now a positive conditional promise over actual stored
fields/payloads, with affine default and rejection of inherently affine fields or
custom Drop. Phantom parameters do not impose Copy. The accepted round also adds
`#[equal]`, recursive literal/range and alternative patterns, and borrowed-binding
guards. Root and direct scalar-payload Bool/integer literal/range tests and
irrefutable fixed-integer range declarations/record leaves are implemented;
refutable record tests, recursive constructor patterns, alternatives, guards,
and `#[equal]` remain. Shallow must-use and
the general unused-value warning are implemented. Base consuming/reference matching
and bounded whole-value generic cleanup are implemented; full hidden effects and
the complete new loan model are not.

## 2. Replace acquisition, calls, and cleanup as one slice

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

Unknown non-Copy T can be discarded, chosen, replaced, and disposed through
supported carriers. Checked family-leaf consumption shares outgoing provenance
proofs; caller actual graphs account for hidden destruction writes. Finite variant
outputs, error propagation, aliased publication, the Result-based Pool/Lease route,
supplier-less empty/error vacancy, and whole-family List[T] forwarding (including
weak mutable member transport) are implemented without Copy/static workarounds.
Grounded publication still restricts recursive source-less cycles; mutable shape
invalidation can forget vacancy, and per-member authorization is not granted.
Preserve that boundary while completing interface-only DATA and hidden effects beyond
bounded finite reconstruction. Next qualify concrete Exclusive member
identity/envelopes, Element/coarse hidden descriptor effects, and broader container
error recovery. Carry readiness, real dependencies, and correlated affine permutations
through replacement, joins, indirect calls, and complete field cleanup.
Use interface permissions and conservative invalidation, not stronger private-body
transport routes or a Copy-only cleanup workaround. Remove
obsolete proof routes only after their valid responsibilities have migrated.

Review diagnostics and ordinary authoring during each boundary change. Show the
original acquisition/borrow, affected storage, and later use or destructor causing
a conflict, with related spans. The bounded 2026-10-17 pass already provides source
excerpts, move origins, and loan origins; structured output, fix-its, and
origin-elision/capture hints remain deferred rather than becoming a parallel polish
track. An invalid program, a checker precision limit, an unsupported facility, and a
toolchain failure need different diagnoses. Make checked public contracts and derived
type properties inspectable apart from bodies, using the same checked program; do not
introduce a separate specification input or semantic checker merely to support
interface review.

Complete partial initialized records and generic custom Drop with the value/reference
migration. Preserve the new disposal timing and explicit Copy promises in callers.
Preserve exact-hole repair, no extraction through a Drop ancestor, and held-result
checks against remaining cleanup. Base consuming/reference matching is implemented.
Root integer literal/range arms and record decomposition through safe reference
edges are implemented. Preserve stored-descriptor leases and per-node Drop/access
checks as recursive patterns expand. Irrefutable fixed-integer range declarations
and direct scalar-payload Bool/integer tests are implemented. Complete refutable
record tests and recursive constructor patterns, then alternatives and
borrowed-binding guards.
Qualify whole-reference transfer versus
[stored-slot lending](design-witnesses.md#reference-matching-and-stored-descriptors),
and [guard view/storage lifetimes](design-witnesses.md#pattern-guards), before claiming
the corresponding pattern slice. These slices share acquisition, exhaustiveness,
and cleanup rules, but need not land in one commit. Shallow must-use
and the general unused-value warning are implemented.

### Uniform acquisition and ordinary borrowed-part delivery

Public named access views, narrowed hooks, mutability-parametric accessors, and
computed/yielding projections are excluded from the chosen baseline. Implement
ordinary split-part factories and composed guards, not a speculative field-set system.
The [authoring witnesses](design-witnesses.md#numeric-layout-and-authoring-checks)
and [pipeline specimen](specimens/streaming-pipeline/README.md) exercise these APIs.

1. Apply one readiness predicate to owning Copy/Move acquisition in locals,
   aggregates, patterns, captures, calls, and returns. Check ordinary reference
   creation for its promised access; check deferred references at activation.
   Remove suspended local transport and storage-only swap/replace entitlements.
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
| Unmarked affine `x: T` reads | Choose `x: &T`, a borrowed view by value, or genuine owned T from intent |
| `mut x: T` | `x: &mut T`; use explicit dereference when replacing the referent |
| `move x: T` / `move mut x: T` | Owned `x: T` / locally writable `var x: T` |
| General `move value` expression | Ordinary value position; acquisition is implicit. Current examples still spell it, so removal waits for their migration |
| Automatic free-function reference adjustment | Explicit borrow/reborrow, not merely deletion of mode tokens |
| Default read match | `match &value` or `match &mut value`; value match now acquires |
| Structural nominal Copy / no_copy proposal | Affine default; mark intended structural Copy declarations positively |
| Lexically retained resource | Keep a named `_guard`; wildcards and remainders now release immediately |
| U64 resident length/index/capacity | Usize; preserve fixed widths for file/wire/domain quantities |
| Private direct-call authority facts | Ordinary interface guarantees; do not leak target-specific permissions |
| Callable-only opaque types | General opaque return machinery with explicit dependency contracts |
| Suspended local/aggregate/capture transport | Require the acquired value's promised access everywhere |
| Storage-only initialized exchange | Check full target readiness at activation; preserve origin invariance |
| Copy-else-shared inferred capture | Shared structural-place captures; `[x]`/`[var x]` explicitly acquire whole-binding owned storage |
| Capture `[move x]` / `[move var x]` | `[x]` / `[var x]`; `consume fn` means consuming invocation only |
| Body-inferred closure invocation | `fn` shared, `mut fn` exclusive, `consume fn` consuming, or explicit Env receiver |

Migrate the standard library, examples, diagnostics, and tests with each change.
Do not retain aliases, dual modes, runtime fallbacks, or permanently tolerated old
syntax. Intermediate committed slices must remain honest, runnable subsets; revise
the implemented reference at the same time. Documentation alone does not deliver
a source/native change.

## 3. Complete ordinary abstraction and borrowing

Parameterized inherent implementations and generic Drop are implemented, including
mixed type/origin binders, inherited method parameters, closed instantiations of
generic owners, and per-instantiation cleanup hooks. Generic Drop supports finite
variant family publication and grounded vacant outputs; concrete Exclusive member
multiplicity, Element/coarse hidden effects, and ungrounded source-less cycles remain
restricted. Parameterized
implementation bounds, coherent traits, ordinary associated types, and origin-indexed families
remain. Implement those with recursive finite layouts. Check
bodies once with rigid parameters. Family well-formedness and higher-ranked bounds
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
captures, explicit whole-binding owned/writable/shared/exclusive entries, visible
invocation access, first-order origin binders, full-domain interface adaptation,
and no hidden heap promotion. Lower selected capture places from the checked
program and qualify the [capture/helper boundary witnesses](design-witnesses.md#shared-capture-places-and-helper-boundaries),
not private callee-body precision. Receiver lending uses actual environment storage.
General opaque returns and associated type equalities must support ordinary library
adapters, not just closures with fixed scalar signatures.

Add tuples, named variant payloads, Array[T,N], bounded const expressions, fixed
operator traits, indexing, and library-based for loops in their dependency order.
`#[equal]` joins the fixed equality surface with its closed structural
implementation and recursive/generic requirement rules.
They do not justify arbitrary compile-time user execution or operator overloading.
Complete named-argument and explicit-slot pipe elaboration only with their
evaluation, acquisition, and cleanup rules, including nested receiving calls and
abandonment before versus after delivery. Keep new surface tied to the same checked representation.

## 4. Qualify useful resources, costs, and authoring

Move Bytes/ByteView onto generic containers/slices and make resident sizes Usize.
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
| External/GPU access | Retain actual storage until quiescence even if a user handle is discarded; separate address stability and completion | All vendors, tensor/shape/scheduling language |
| Dynamic erasure | Explicit borrowed versus owning storage, object validity and dispatch compatibility | Implicit boxing or unrestricted family erasure |
| Editor/package tooling | Shared syntax/checked facts, deterministic no-user-code checking | Persistent semantic platform or self-hosting |

Safe references need a documented operational memory model before aggressive
aliasing assumptions or public unsafe APIs: provenance, initialization, alignment,
interior mutation, and foreign access cannot be inferred from &mut spelling alone.
Keep solver/proof tools optional; source safety cannot rely on an unqualified solver.
Before proposing verification interfaces, select a concrete property and state its
assumptions, memory model, and trusted lowering/runtime boundary. Reuse authoritative
checked facts rather than reconstruct semantics in a separate tool. A proof against
a specification does not establish that the specification matches the user's intent,
or verify the compiler that lowers it. No proof DSL, plugin framework, or new modeling
language is required by this core.

Computed access/writeback and projections are excluded. If reconsidered, use a
transformed-value accessor, not only stored-field borrowing. Compare an owned result, callback, and
explicit guard against a yield-once projection, including post-access effects,
abandoned control flow, cleanup, and failure; writeback is not resource completion.
No projection feature is adopted by that comparison. A concrete workload benefit
and a coherent contract can justify adoption before implementation; native delivery
must represent those effects and qualify checking/frame/allocation costs rather
than import another language's access conventions piecemeal.

## Decisions deliberately outside the next core

No public access views, narrowed hooks, mutability-parametric accessors, computed
projections, general authority/effect-row language, transport-only callable contracts,
allocation-reusing lifetime reset, exposure-specific invariant retyping, pinning,
deep higher-rank polymorphism, type-parameterized associated families, or implicit
dynamic objects are adopted. These are explicit scope decisions with reconsideration
conditions above, not forgotten design questions. Neither routine restoration
clauses nor a universal releasing-Drop restriction is part of this baseline.
Algorithm/ABI details and future platform contracts remain evidence gates, not
blanket permission to improvise.

Changes require a concrete counterexample, material cost, or authoring need and
reconciliation at the core-design owner. Preserve the goal, not a past mechanism.
