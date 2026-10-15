# Roadmap

The [core design](core-design.md) is the accepted value/reference redesign.
The [language reference](language.md) describes the partially migrated compiler.
This roadmap orders replacement of that implementation; it does not preserve
superseded semantics, declare draft features delivered, or assign release dates.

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
hidden descriptor effects and interface DATA before unknown generic destruction.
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
arguments, bounded receiver borrowing, positive nominal Copy, value/reference
matching, modular invocation/destruction, target-sized resident counts, and complete
generic ownership. Associated types, origin-indexed families, ordinary closures,
and general return-position opacity are the practical abstraction direction.
[Design witnesses](design-witnesses.md) expose required relationships and negatives.

The test-only [bounded transition model](conformance.md#bounded-ownership-model)
now exercises initialized owned fields, descriptor lineage, call reservations,
conservative destruction, and held results. Bounded slot scenarios distinguish
lending, shared descriptor copies, and initialized exchange, including inherited
storage dependencies and shared-access clamps. It is not wired into source checking
or native lowering.

Before replacing access checking, complete its executable model for initialized
places, loan liveness, call reservation/activation, unknown destruction, and returned
dependencies. A small model should reject an escaping reservation, conflicting
activation, and cleanup that invalidates a held result. Counterexamples can revise
the core contract; passing a finite model is not a soundness proof or a native route.
Do not make the model a second production evaluator.

Resolve representation and algorithm details against those contracts, not by
implementing ambiguous source forms and treating the output as their meaning.
In particular, direct explicit &mut argument reservation is a Vero extension that
needs its own argument/cleanup analysis. Generic Drop must have a conservative
usable-input contract before abstract callers or collections depend on it.

Bracket attributes are checked rather than ignored as comments. `#[copy]` and
`#[must_use]` are supported; unknown, malformed, duplicate, or misplaced attributes
diagnose. Nominal Copy is now a positive conditional promise over actual stored
fields/payloads, with affine default and rejection of inherently affine fields or
custom Drop. Phantom parameters do not impose Copy. This does not qualify
redesigned matching, unknown destruction, or the complete new loan model.

## 2. Replace acquisition, calls, and cleanup as one slice

The [current acquisition/call rules](language.md#types-and-access) and
[finite borrowing boundary](language.md#references-and-function-origins) are the
migration foundation. [Conformance](conformance.md#coverage-and-evidence-navigation)
owns their qualified source/native cases; that evidence does not complete interface-only DATA,
the full hidden-effect boundary, unknown destruction, or redesigned matching.

Preserve owning headers, explicit ordinary references, and checked acquisition plans
while completing callable and modular invocation. Keep frozen addresses, whole-boundary
activation, no first-class reservation value, cancellation before crossed cleanup,
and genuine retained-loan negatives. Guards remain independent of access authority;
result-qualified readiness grants no underlying-slot or inverse Result-to-Slot
privilege. Machine by-address passing does not change source ownership. Do not
restore nonowning parameter modes or recheck generic source during specialization.

Complete interface-only DATA and hidden effects beyond the bounded finite caller
reconstruction, then extend
family/result envelopes beyond their finite whole-value closure. Qualify generic
discard, chooser, replacement, and container error recovery
with unknown non-Copy T. Use interface permissions and conservative invalidation, not
stronger private-body transport routes or a Copy-only cleanup workaround. Remove
obsolete proof routes only after their valid responsibilities have migrated.

Review diagnostics and ordinary authoring during each boundary change. Show the
original acquisition/borrow, affected storage, and later use or destructor causing
a conflict, with related spans and structured output. An invalid program, a checker
precision limit, an unsupported facility, and a toolchain failure need different
diagnoses. Make checked public contracts and derived type properties inspectable
apart from bodies, using the same checked program; do not introduce a separate
specification input or semantic checker merely to support interface review.

Complete partial initialized records and generic custom Drop with the value/reference
migration. Preserve the new disposal timing and explicit Copy promises in callers.
Preserve exact-hole repair, no extraction through a Drop ancestor, and held-result
checks against remaining cleanup. Default consuming match is a breaking change.

### Access-view qualification and delivery

[Named access views](core-design.md#named-access-views) and checked narrow hooks are
a direction to qualify, not a feature obligation regardless of cost. Resolve the
[authoring witnesses](design-witnesses.md#numeric-layout-and-authoring-checks) before
stabilizing affected owner APIs. Compare complete library APIs: narrow arguments,
a factory returning split borrowed views once for the operation, composed resource
guards, and named access views. Do not compare only against repeated manual reference
record construction. Include private fields, generic helpers, and callbacks so an
apparently simpler concrete example does not hide the abstraction cost elsewhere.

**Earn-its-place gate:** retain the mechanism only for a meaningful improvement in
whole-task composition and reviewability after counting declarations, caller setup,
diagnostics, representation, and checking cost. Token counts or an isolated attractive
signature are insufficient. If simpler library composition is comparable, simplify
or replace the mechanism rather than finish it because a prototype already exists.
Use bounded prototypes only to resolve concrete uncertainties; they are not evidence
of complete support. Assess helper access and cleanup precision separately: a need
for narrower cleanup does not alone justify first-class public views or trait view
members. Compare a smaller checked cleanup-only contract as well as guard composition.

If named access views pass that gate, implement them in runnable slices:

1. **Checked contract and surface.** Select one declaration/borrow spelling against
   the complete examples. Validate membership, containment/disjointness, and per-view
   validity once at declarations. Retain one checked contract for call dependencies,
   retained loans, implicit hooks, and native lowering; retire whole-owner-only
   assumptions at those consumers rather than add independent permission heuristics.
2. **Nominal source/native slice.** Carry views through explicit borrowing, bounded
   receiver adjustment, reservations, frozen suppliers, results, and caller-slot
   effects. Qualify the private-field processor, including parameterized owners,
   one-pointer passing, and real overlap/ancestor negatives. Start when the public
   DATA/hidden-effect obligations needed by this slice are closed; unrelated future
   facilities are not prerequisites. Do not bypass an unmet obligation with private
   body knowledge or whole-owner fallback.
3. **Narrow hooks on that contract.** Reuse the same access restriction for Drop;
   preserve conditional initialization, held results/RHS values, lexical timing,
   and all post-hook field cleanup. Qualify the counter-plus-ByteView positive and
   observing-field negatives. Unknown non-Copy field destruction remains unsupported
   until its checked effects are delivered, never silently harmless.
4. **Generic composition with section 3.** Deliver finite trait view members and
   promised relationships, then the same helper through callbacks and abstract Self.
   A concrete-only slice must be documented as such, not completion of access views.

Each slice includes diagnostics explaining the declared access and later conflicting
use/cleanup, updates to the current reference, affected real CLI paths, and the
required debug/release gates. Measure against the same library controls, including
checker scaling; do not obtain acceptance with Copy/static bounds, hidden clones,
boxing, unsafe escapes, or altered application behavior. Syntax recognition alone
never advances the support claim.

Mutability-parametric accessors remain an investigation, not part of this direction.
Require real shared/exclusive accessor duplication before adding another parameter
dimension. Scoped computed writeback remains a separate question in section 5;
projections do not themselves fix a broad whole-owner access contract.

### Source migration is semantic, not textual

| Earlier construct | Semantic migration |
|---|---|
| Unmarked affine `x: T` reads | Choose `x: &T`, a borrowed view by value, or genuine owned T from intent |
| `mut x: T` | `x: &mut T`; use explicit dereference when replacing the referent |
| `move x: T` / `move mut x: T` | Owned `x: T` / locally writable `var x: T` |
| Automatic free-function reference adjustment | Explicit borrow/reborrow, not merely deletion of mode tokens |
| Default read match | `match &value` or `match &mut value`; value match now acquires |
| Structural nominal Copy / no_copy proposal | Affine default; mark intended structural Copy declarations positively |
| Lexically retained resource | Keep a named `_guard`; wildcards and remainders now release immediately |
| U64 resident length/index/capacity | Usize; preserve fixed widths for file/wire/domain quantities |
| Private direct-call authority facts | Ordinary interface guarantees; do not leak target-specific permissions |
| Callable-only opaque types | General opaque return machinery with explicit dependency contracts |

Migrate the standard library, examples, diagnostics, and tests with each change.
Do not retain aliases, dual modes, runtime fallbacks, or permanently tolerated old
syntax. Intermediate committed slices must remain honest, runnable subsets; revise
the implemented reference at the same time. Documentation alone does not deliver
a source/native change.

## 3. Complete ordinary abstraction and borrowing

Implement parameterized nominal types/implementations, recursive finite layouts,
coherent traits, ordinary associated types, and origin-indexed families. Check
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
public dependency/variance properties, explicit owned/exclusive captures, and no
hidden heap promotion. Receiver lending uses actual environment storage. General
opaque returns and associated type equalities must support ordinary library adapters,
not just closures with fixed scalar signatures.

Add tuples, named variant payloads, Array[T,N], bounded const expressions, fixed
operator traits, indexing, and library-based for loops in their dependency order.
They do not justify arbitrary compile-time user execution or operator overloading.
Complete named-argument and pipe elaboration only with their evaluation, acquisition,
and cleanup rules. Keep new surface tied to the same checked representation.

## 4. Qualify useful resources, costs, and authoring

Move Bytes/ByteView onto generic containers/slices and make resident sizes Usize.
Preserve byte/text distinctions, explicit conversions, empty no-allocation behavior,
zero-sized element obligations, and allocation-refusal ownership. Prefer inline
container metadata; measure allocation counts rather than claiming it zero-cost.
Fallible growth covers payload plus metadata and packages failure without allocation.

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

## 5. Probe later constraints before stabilizing their interfaces

| Boundary | Chosen direction / required bounded probe | Not a prerequisite now |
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

Compare scoped computed access/writeback semantics now using a transformed-value
accessor, not only stored-field borrowing. Compare an owned result, callback, and
explicit guard against a yield-once projection, including post-access effects,
abandoned control flow, cleanup, and failure; writeback is not resource completion.
No projection feature is adopted by that comparison. A concrete workload benefit
and a coherent contract can justify adoption before implementation; native delivery
must represent those effects and qualify checking/frame/allocation costs rather
than import another language's access conventions piecemeal.

## Decisions deliberately outside the next core

No general authority/effect-row language, transport-only callable contracts,
allocation-reusing lifetime reset, exposure-specific invariant retyping, pinning,
deep higher-rank polymorphism, type-parameterized associated families, or implicit
dynamic objects are adopted. These are explicit scope decisions with reconsideration
conditions above, not forgotten design questions. Algorithm/ABI details and future
platform contracts remain evidence gates, not blanket permission to improvise.

Changes require a concrete counterexample, material cost, or authoring need and
reconciliation at the core-design owner. Preserve the goal, not a past mechanism.
