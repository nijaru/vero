# Abstraction and evolution — generics, protocols, dispatch, and subtyping

Status: **active vNext design direction**. This document refines the generic and
protocol portions of `vnext-design-baseline.md`.

The goal is to preserve the strongest properties of Rust/Swift/Carbon-style
static abstraction without inheriting the solver complexity, object-safety
restrictions, contextual coherence problems, or library-evolution traps that
appear once a large ecosystem depends on early defaults.

## Decision summary

Kero should use:

1. definition-checked generics only for normal Kero source;
2. explicit nominal protocol conformance with global coherence;
3. capability-neutral generic parameters — no hidden `Copy`, relocation,
   ownership, or concurrency requirements;
4. associated types from the start of the mature abstraction model;
5. no general overlapping semantic specialization;
6. no general free-function overload sets or score-based overload resolution;
7. explicit dynamic erasure, with allocation/storage policy visible;
8. **method-level** dynamic-dispatch compatibility instead of an all-or-nothing
   “object safe protocol” category;
9. no class inheritance and no general nominal subtype lattice;
10. no C#-style special generic universe for dependent/view values;
11. public protocols explicitly classified for downstream conformance/evolution;
12. a compatibility checker that treats protocol changes as semantic API changes,
    not merely syntax diffs;
13. statically materializable ordinary value types in the initial general
    language; slices/dynamic interfaces use explicit sized view handles instead
    of a pervasive dynamically-sized-type hierarchy;
14. opaque foreign and future scalable-hardware values handled as explicit
    restricted categories rather than retroactively weakening every generic
    assumption.

## Why constrain the abstraction system early

Powerful generic systems tend to become compiler architecture.

Rust's next-generation trait solver has required almost four years of focused
work and is described by the Rust project as its largest compiler change since
the initial release. The rewrite fixes more than 200 known issues and is needed
to close soundness holes and unblock higher-ranked/associated-type/async work.
Rust is also still designing a sound subset of specialization and a dedicated
trait-evolution mechanism.

References:
- <https://blog.rust-lang.org/2026/08/21/enabling-next-solver-on-nightly/>
- <https://rust-lang.github.io/goals/2026/specialization.html>
- <https://rust-lang.github.io/goals/2026/library-trait-evolution-experiment.html>

Kero has no compatibility reason to start with the hard version.

## 1. Definition-checked generics

A generic body is checked once against the capabilities/protocol requirements in
its signature.

```text
fn max[T: Ord](a: T, b: T) -> T:
    if a < b: b else: a
```

The implementation cannot silently use an operation that happens to exist on
some later concrete instantiation.

Benefits:

- local diagnostics at the generic definition;
- stable public contracts;
- predictable name lookup;
- no C++ SFINAE/substitution-error programming model;
- no repeated semantic type-checking per instantiation;
- better partial-program and agent tooling;
- generic callers need only satisfy a finite declared requirement set.

Carbon's checked-generics work reaches the same conclusion for public APIs,
while retaining template generics mainly for C++ migration. Kero has no need to
carry the migration mechanism into its own source language.

Reference:
- <https://github.com/carbon-language/carbon-lang/blob/trunk/docs/design/generics/overview.md>

Foreign C++ templates are consumed through generated/foreign adapters rather
than by adding late-checked Kero template semantics.

## 2. Capability-neutral type parameters

A plain generic parameter means **only** “some Kero value type” under the
operations used by the declaration.

It must not silently imply:

- `Copy`;
- `Relocatable`;
- `Send`;
- `Sync`;
- shared ownership;
- trivial destruction;
- byte-readability/constructibility;
- a future verification property.

If a generic operation actually relocates `T`, it requires `T: Relocatable`.
If it copies, `T: Copy`. If it crosses a worker boundary, `T: Send`.

This avoids the exact evolution pressure Rust is now encountering: new implicit
`Move`, `Forget`, or sizing bounds on old traits make later opt-out types much
harder to use and require trait-evolution machinery.

The compiler can infer and offer a fix-it for missing requirements in local or
unpublished code, but public metadata records only explicit requirements.

## 3. Associated types are foundational, not decorative

Kero needs associated types for:

- borrowing iteration;
- collections;
- numeric abstractions;
- parsers/cursors;
- storage/device providers;
- async callable abstractions;
- projections;
- protocol families where adding generic parameters to every use would be noisy
  and semantically backwards.

Example shape:

```text
protocol Iterable:
    type Element
    type Iterator

    fn iter(self) -> Iterator
```

Associated types themselves also have capability-neutral defaults. Declaring
`type Element` does not imply `Element: Copy` or another operational property.

Swift's current work to suppress implicit `Copyable`/`Escapable` assumptions on
associated types is a concrete warning about baking such defaults into the first
version of a protocol system.

Reference:
- <https://github.com/swiftlang/swift-evolution/blob/main/proposals/0503-suppressed-associated-types.md>

## 4. Explicit conformance and coherence

Conformance is nominal and explicit:

```text
extend MyType: Hash:
    ...
```

There is exactly one semantic implementation of a protocol for a concrete type
and argument set, independent of which imports happen to be in scope.

The initial orphan rule should remain conservative:

> an ordinary conformance may be defined only in the package that owns the
> nominal type or the package that owns the protocol.

Third parties use a transparent/newtype wrapper when they need another semantic
conformance.

This prevents import-dependent behavior and “two unrelated packages both taught
someone else's type someone else's protocol” conflicts.

Carbon also makes coherence a core checked-generics property because it removes
both package conflicts and the need for generic-code disambiguation.

Reference:
- <https://docs.carbon-lang.dev/docs/design/generics/terminology.html>

## 5. No general overlapping semantic specialization

Do not initially allow:

```text
impl[T] P for T
impl P for SpecificT   # silently wins
```

when both are semantic conformances selected by a “most specialized” search.

Rust has kept specialization unstable for years and its 2026 project still needs
to identify a sound minimal design. Carbon has a coherent specialization model,
but it adds another substantial layer of implementation-selection semantics that
Kero does not yet need.

Kero separates two ideas:

- **semantic conformance selection**: one coherent answer;
- **compiler specialization**: optimize a checked generic for the known concrete
  type while preserving that same answer.

A library that genuinely needs distinct behavior uses an explicit named API,
wrapper type, or strategy value. Performance-specific code generation belongs to
optimization/scheduling, not hidden method-resolution semantics.

## 6. Conditional conformances

Conditional conformance is useful and should be supported where uniqueness is
mechanically provable:

```text
extend List[T]: Eq where T: Eq
```

The checker must reject combinations that could overlap with another legal
conformance under future substitution.

Publishing a broad conditional conformance is a semver-significant action because
it can change which generic code becomes legal. The API compatibility tool must
model this, not treat a conformance as “just another declaration”.

## 7. Protocol ownership and evolution classes

Public protocols should state whether downstream packages may conform to them.
Working terminology:

```text
sealed protocol P   # conformances owned by defining package
open protocol P     # downstream conformances permitted
```

Exact keywords are open; the distinction is not.

### Sealed protocols

A sealed protocol gives the defining package more evolution freedom and permits
compiler reasoning over the closed conformance set when the package/version
contract allows it.

Use for:

- low-level operational protocols;
- implementation details;
- protocols whose exhaustive conformance set matters;
- internal standard-library machinery.

### Open protocols

An open protocol is an ecosystem extension point. Its evolution budget is much
stricter because arbitrary external conformances exist.

Adding a mandatory requirement is source-breaking.

Adding a defaulted requirement is **not automatically non-breaking**. New method
names can affect lookup/ambiguity and a default may alter semantics for existing
conformances. Kero's compatibility tool should classify the change explicitly.

Swift's binary evolution documentation illustrates how few protocol changes are
truly harmless once ABI/source compatibility matters, and Rust has created a
2026 Library Trait Evolution experiment because trait hierarchy refactoring is
already painful.

References:
- <https://github.com/swiftlang/swift/blob/main/docs/LibraryEvolution.rst>
- <https://rust-lang.github.io/goals/2026/library-trait-evolution-experiment.html>

Kero should not promise that an open protocol can evolve arbitrarily without a
major-version/source compatibility event.

## 8. Protocol requirements versus helper methods

Only methods declared as protocol requirements participate in conformance and
generic method lookup through the protocol.

A helper added later in a library extension is not secretly a new virtual/
generic requirement and must not alter witness selection.

Avoid Swift-like situations where protocol-extension methods and requirements
have subtly different dispatch/override behavior.

For foreign nominal types, arbitrary third-party “extension methods” should not
become inherent methods in global dot lookup. If the package owns neither type
nor protocol, prefer a namespaced free function or wrapper. This keeps method
lookup local and import-stable.

## 9. Dynamic erasure is explicit

Static protocols and runtime existential values are different abstractions.

Conceptual standard forms remain:

```text
DynRef[P]    # borrowed shared erased value
DynMut[P]    # borrowed exclusive erased value
DynBox[P]    # owning erased value
```

Exact names can change.

Required properties:

- erasure is visible in source/type;
- `DynRef`/`DynMut` do not allocate merely to erase type identity;
- an owning erased representation states whether it allocates, uses inline
  storage, or uses caller/provider storage;
- no implicit RC;
- indirect calls are explicit in KIR/cost reports;
- dependent references remain tied to their source owner as usual.

Swift's `any P` work supports the useful distinction between “P as a generic
constraint” and “a runtime erased P value”. Kero should make that distinction
from the first stable version.

Reference:
- <https://github.com/swiftlang/swift-evolution/blob/main/proposals/0335-existential-any.md>

## 10. Dynamic compatibility is method-level

Do **not** repeat Rust's historical all-or-nothing object-safety rule where one
non-dispatchable method prevents the whole protocol from having an erased value.

A protocol can be erased if its representation contract supports erasure. Each
requirement independently states/derives whether it can be invoked through that
erased representation.

For example:

```text
protocol Service:
    fn name(self) -> Str             # dyn-dispatchable
    generic fn map[T](...) -> ...    # static-only unless explicitly erased
```

A `DynRef[Service]` can call `name`; attempting the generic static-only method
through the erased reference is a local compile error.

Rust's 2026 async-dyn project is explicitly moving toward this **method-scope dyn
compatibility** because the old rule made a single incompatible method disable
the whole trait.

Reference:
- <https://rust-lang.github.io/goals/2026/afidt-box.html>

Kero can start with the corrected model.

## 11. Associated types in erased values

An erased protocol value must bind enough associated-type information for each
runtime-dispatched method to have a complete ABI.

Conceptual future spelling:

```text
DynRef[Iterator where Element = Byte]
```

Do not freeze syntax yet.

If an associated type is not bound and a particular method requires it in its
runtime signature, that method is unavailable through that erased value.

This keeps erasure precise rather than forcing all associated types into global
runtime metadata.

## 12. Async dynamic dispatch follows explicit storage policy

The direct-style async reset avoids a source-level `Future` return type for every
async method. Dynamic dispatch still has a frame-size problem: the caller may not
know the concrete callee's continuation storage requirement.

Therefore erased async calls use an explicit dynamic frame-storage strategy:

- caller-provided storage;
- scoped runtime arena;
- explicit box/allocation;
- another provider contract.

No ordinary `await dyn_ref.method()` silently heap-boxes merely because the
callee type was erased.

Rust's 2026 async-dyn work has reached the same important principle: static
trait calls remain allocation-free, and boxing for dynamic calls should be a
call-site/storage choice rather than something forced on every implementation.

## 13. No class inheritance or general nominal subtyping

Kero does not need a second object-oriented dispatch/type hierarchy.

Use:

- composition for storage/data reuse;
- protocols for behavioral abstraction;
- explicit dynamic erasure for runtime polymorphism;
- enum/ADT variants for closed alternatives.

Consequently there is no ordinary `Derived <: Base` class relation to complicate
reference variance or field layout.

## 14. Keep variance/subtyping deliberately small

Kero should not expose a broad variance calculus to ordinary source.

### Dependency shortening

The compiler may always shorten a dependent value's valid use interval. This is
an internal proof weakening (“requires no longer than X”), not a user-visible
lifetime subtype relation.

### Nominal generic types

Without a nominal class subtype hierarchy, ordinary `Container[A]` versus
`Container[B]` covariance buys little and can interact badly with mutation.
Treat generic nominal types as exact/invariant by default.

### Function types

Function pointer/callable signatures are exact apart from explicitly specified
safe coercions such as noncapturing closure -> compatible function pointer.
Avoid a general contravariant/covariant function-subtyping lattice unless real
higher-order workloads require it.

### `Never`

`Never` remains the bottom type for expression/control-flow unification. This is
simple because it represents no returning value rather than a class subtype
hierarchy.

The intent is to keep dependency reasoning sophisticated **inside the compiler**
without forcing users to learn a separate variance system for every generic API.

## 15. Higher-order callbacks use ownership, not lifetime binders

A callback parameter is shared-borrowed by default like any other parameter.
Therefore the callee cannot retain it after the call without owning it. This
naturally makes the ordinary higher-order function nonescaping:

```text
fn visit[F: Callable[Item, ()]](items: Span[Item], f: F):
    ...
```

If an API needs to store the callback, it takes ownership or requests an
explicit erased owning callback representation.

The closure's own dependency set tracks any borrowed captures. This handles many
cases that require higher-ranked lifetime syntax in Rust without exposing
lifetime binders in Kero source.

Keep the callable capability family small:

- call once / may consume captures;
- call mutably multiple times;
- call read-only multiple times.

Do not add a second `@escaping` marker when ordinary ownership already states
whether the callee can store the callback.

Call cardinality (`zero-or-one`, `exactly-one`, `many`) can be computed in KIR
and exposed in metadata where useful. It should become source syntax only if an
opaque API needs a guarantee that cannot otherwise be expressed.

## 16. No general dynamically-sized value hierarchy in the initial language

Rust's 2026 Sized Hierarchy work demonstrates that `Sized` versus `?Sized` was
too coarse: extern types have no known size even at runtime, while scalable
vectors have a runtime-stable size unknown at compile time.

Reference:
- <https://rust-lang.github.io/goals/2026/scalable-vectors.html>

Kero can avoid importing that entire hierarchy into normal general-purpose
values.

Initial rule:

> Every ordinary materialized Kero value type has a statically known storage
> representation for its compilation target.

Dynamic data uses **sized handles**:

- `Span[T]` instead of an unsized `[T]` value;
- `Str` instead of an unsized string value;
- `DynRef[P]` instead of an unsized bare existential object;
- opaque foreign types only behind pointer/handle APIs.

This keeps structs, locals, generics, destruction, and ABI lowering much simpler.

### Future scalable hardware values

SVE/RISC-V-V style scalable vectors genuinely have runtime-dependent physical
width. Do not pretend they are ordinary storable generic values.

A hardware profile may add an explicit restricted value category such as
`ScalableSimd[T, N]` with target-feature and storage-operation constraints. It
can participate in specialized numeric protocols without retroactively changing
what every `struct[T]` or `List[T]` means.

If real workloads later demonstrate a need for general runtime-sized values,
Kero can add a carefully named capability/category with evidence. Do not start
with a universal opt-out `?Sized` mechanism merely because Rust has one.

## 17. Open versus closed enums

Ordinary enums remain closed and exhaustively matched.

A public/foreign domain that must tolerate future cases uses an explicit
open/non-exhaustive representation. Consumers must include an unknown/fallback
case, and a stable binary boundary must define the unknown-value representation.

This keeps exhaustive pattern matching useful for normal source while supporting
protocol/OS/FFI enums that truly evolve independently.

The API compatibility tool treats changing a closed enum's cases as a source
compatibility event.

## 18. Error types are ordinary API types

Kero should retain `Result[T, E]` rather than a separate typed-throws/effect type
system.

A public concrete error enum is intentionally precise and therefore constrains
API evolution. Libraries that want an evolvable error surface can use:

- an explicitly non-exhaustive/open error enum;
- an opaque owning error wrapper;
- an explicit dynamic error protocol/object at an application boundary.

Do **not** infer structural unions of every transitively possible error. Swift's
typed-throws design explicitly notes that concrete error types can restrict
library evolution; Kero should make precision a conscious API decision.

`?` remains built in for `Result` and `Optional`, with coherent explicit error
conversion. Do not generalize it into an arbitrary user-defined “Try” control
protocol until a compelling non-Result workload exists.

## 19. Generic code generation and cost

Static protocol generics promise no mandatory runtime witness lookup or hidden
boxing. The compiler may monomorphize, inline, deduplicate identical generated
bodies, and specialize optimizations.

Kero should permit implementation sharing only when it preserves the source cost
contract — for example, outlining common machine code without introducing an
otherwise-unavoidable indirect protocol dispatch.

A future explicit size-optimized erasure/dictionary mode can trade code size for
runtime dispatch if applications request it. Do not silently make normal static
generics switch between C++-like direct calls and Swift-like witness-table calls
based on an opaque compiler heuristic.

The compiler cost report exposes:

- number of specializations;
- code size attributed to a generic;
- indirect calls/type erasures;
- allocations due to erased storage;
- optimization/devirtualization results.

## 20. Solver complexity budget

Before adding a generic/type-system feature, require a bounded answer to:

- what are the solver goals?
- can selection depend on imports/context?
- can the rule recurse/cycle?
- can a new declaration change old program meaning?
- does type checking require monomorphization?
- can diagnostics identify one missing requirement rather than dump an internal
  proof tree?
- is worst-case compilation behavior acceptable?

Do not turn the type system into a general logic programming environment merely
because it is possible.

## 21. Compatibility metadata and tooling

The compiler should emit a normalized public API signature containing:

- generic parameters and explicit operational capabilities;
- protocol requirements/associated types;
- conformance openness/sealing;
- declared conformances and conditions;
- dynamic-dispatchable requirement set;
- ownership/dependency contracts;
- effects/negative guarantees;
- enum openness;
- layout/ABI promises where explicitly requested.

`kero api diff` should classify changes as at least:

- source compatible;
- source potentially breaking (lookup/new conformance/default method);
- source breaking;
- ABI irrelevant because package rebuild required;
- stable-ABI compatible/breaking for explicitly stable boundaries.

This should exist before Kero has a large package ecosystem, not after library
authors discover that protocol evolution is guesswork.

## 22. Acceptance suite

Before stabilizing the abstraction system, require:

1. borrowing iterator with associated `Element`/`Iterator` and dependent refs;
2. non-`Copy`, non-relocatable element through generic algorithms;
3. conditional coherent conformance graph;
4. conflicting orphan conformance diagnostic;
5. open versus sealed protocol evolution cases;
6. add-default-method compatibility analysis;
7. `DynRef[P]` for protocol containing one static-only generic method;
8. erased associated type binding;
9. allocation-free borrowed erasure;
10. owning erasure with explicit inline/heap storage policy;
11. async method static dispatch without allocation;
12. async erased dispatch with explicit frame storage;
13. dependent/view type through generic algorithm with no C#-style opt-in
    anti-constraint;
14. opaque C type usable only through handles;
15. scalable SIMD experiment kept out of normal struct layout;
16. compiler stress tests for recursive constraints and ambiguous inference;
17. compare generic compile time, binary size, diagnostics, and runtime against
    Rust, Swift, C++, Carbon experiments, and Go interfaces where analogous.

## Current recommendation

The important simplification is:

> Kero should be powerful in **explicit declarations**, not powerful in hidden
> search.

Checked generics, associated types, coherent conformances, structural dependency
facts, and explicit erasure cover the majority of modern systems/application
abstraction without requiring specialization search, contextual instances,
class subtyping, lifetime binders, or implicit boxing.