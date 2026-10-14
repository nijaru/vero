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

The checked-IR preparation foundation is implemented: calls and abandoned prefixes
carry owned operands or captured reference recipes, and argument copies are explicit checked
operations. Native preparation consumes that plan; specialization preserves it
without choosing copies from pass modes. Source headers and native entries now own
values; `var` changes only local binding writability. Drop receives an owned exclusive
descriptor to exact dying storage, including immutable owners. Finite descriptor-slot
lending now separates storage-validity guards from referent access: children retain
the outer slot region, while shared copies and whole displacement keep their
independent data validity. Source-function direct exclusive arguments and adjusted
dot receivers now use pending address guards, whole-boundary activation, and selective
cancellation before cleanup. Intrinsic receivers share that lifecycle and their inputs
own values or explicit reference descriptors. Initialized exchange now owns explicit
exclusive inputs under storage-only transport entitlement and shares address
reservation, activation, and cancellation.
Finite known result capability routes, including through references, now have a
producer-checked joint-usability minimum against continuing caller slots; private body
Q matrices no longer grant caller privileges. Result-qualified observations preserve
selected branch relationships and survive unrelated sibling writes without granting
underlying-slot authority. Conditional guard availability remains separate from Q.
Ordinary preparation checks every known actual capability even through opaque
formal parameters; generic identity no longer hides suspended inputs. Mutable shape
invalidation also follows actual hidden exclusive paths, with Shared clamps and
before-call targets. Finite whole-family results now use declaration-compatible
supplier sets and producer-checked public minima; changing-source branches do not
need a fixed private identity route. Hidden descriptor-content effects remain
unfinished. This does not complete modular DATA/opaque-family effects,
repeated/recursive referent schemas, unknown destruction, or matching migration.

Migrate parameter headers, expressions, patterns, method receivers, checked calls,
and native entries to values and explicit borrowed types. Remove the nonowning
read preparation/ABI proposal rather than adding a second mode family alongside it.
Owned values may use an efficient by-value or by-address machine convention without
changing source ownership. Do not rerun generic source checking during specialization.

Ordinary arguments now require explicit & / &mut / dereferencing / reborrowing,
including qualified receivers and intrinsic inputs. Dot receiver elaboration is
separate. Source parameter mode aliases reject; standard APIs and records callers
use owned values or explicit reference types. Callable receivers remain unfinished.
Preserve this preparation boundary while completing callable and modular invocation:
frozen addresses, whole-boundary activation, no first-class reservation value,
correct cancellation before crossed cleanup, and genuine retained-loan negatives.

Complete hidden descriptor effects and interface-only DATA contracts, then extend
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

Qualify helper extraction, generic wrapping, and callback substitution against the
same public contract as facilities arrive. For field-disjoint helpers, use narrow
references and named view records first; a broad &mut Self signature cannot recover
private-body privileges. If representative APIs still require repeated scaffolding,
review explicit public access views before stabilizing those APIs. Do not qualify
composition by adding Copy/static bounds, hidden clones, boxing, or unsafe escapes.
The [authoring witnesses](design-witnesses.md#numeric-layout-and-authoring-checks)
own the accept/reject relationships; general view-type syntax remains unadopted.

Immediate wildcard disposal is implemented for plain let, owned record/payload
patterns, and consuming catchalls. Discarded components clean up before continuation
in declaration order; named _guard retains lexical lifetime, and borrowed wildcards
never destroy referents. This does not qualify unknown generic destruction, partial
initialized records or redesigned value/reference matching.

MustUse is now independent of affinity: unmarked expression statements acquire and
clean up their values, while marked owned aggregates (including List elements) still
require acknowledgement. Abstract T has no visible marker; unknown owned destruction
remains unsupported. Positive nominal Copy and owning source headers are implemented.

Complete partial initialized records and generic custom Drop with the value/reference
migration. Preserve the new disposal timing and explicit Copy promises in callers.
Preserve exact-hole repair, no extraction through a Drop ancestor, and held-result
checks against remaining cleanup. Default consuming match is a breaking change.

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

Scoped computed access/writeback is a later comparison, not an adopted projection
feature. If a real accessor needs it, compare an ordinary owned result, callback, and
explicit guard against a yield-once projection. Account for post-access effects,
abandoned control flow, cleanup, and failure; writeback is not resource completion.
Measure checking and native frame/allocation costs before importing another
language's access conventions.

## Decisions deliberately outside the next core

No general authority/effect-row language, transport-only callable contracts,
allocation-reusing lifetime reset, exposure-specific invariant retyping, pinning,
deep higher-rank polymorphism, type-parameterized associated families, or implicit
dynamic objects are adopted. These are explicit scope decisions with reconsideration
conditions above, not forgotten design questions. Algorithm/ABI details and future
platform contracts remain evidence gates, not blanket permission to improvise.

Changes require a concrete counterexample, material cost, or authoring need and
reconciliation at the core-design owner. Preserve the goal, not a past mechanism.
