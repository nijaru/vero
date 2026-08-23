# Dependent values and projections

Status: research direction. This document does not change the `general-program-v0` source profile.

## Summary

Kero should keep ordinary ownership simple while removing the long-term abstraction ceiling created by only supporting simple borrowed-return anchors.

The proposed direction is:

1. keep local lifetimes/provenance compiler-inferred;
2. model provenance as a general compile-time **dependency set** attached to non-owning values;
3. propagate dependencies automatically through ordinary values, aggregates, optionals/results, and generic containers;
4. add small zero-cost standard view primitives (`Ref[T]`, `MutRef[T]`, `Span[T]`, and an eventual exclusive span form) from which libraries can build arbitrary user-defined views;
5. retain direct `borrow T` / `mut T` projections for the common case instead of forcing wrapper types everywhere;
6. require explicit source dependencies only when a public result can depend on multiple input anchors and the relationship cannot be inferred uniquely;
7. keep all dependency metadata compile-time only and erase it before ordinary backend lowering.

The target rule is:

> Hide proof machinery when the compiler can prove the relationship. Expose a dependency only when the public contract is genuinely ambiguous.

This is intentionally not Rust-style lifetime syntax as Kero's normal programming model.

## Motivation

General-program v0 deliberately supports only simple borrowed returns: a result may be anchored to `self` or the sole provenance-carrying borrowed input. `Str` and `Span[T]` are compiler-known views and dependency unions already propagate through aggregates.

That is a good v0 restriction but should not become Kero's final abstraction boundary. A mature systems language needs libraries to express zero-copy relationships for:

- matrix and tensor views;
- parser cursors and syntax slices;
- packet and database-page views;
- tree and graph node references;
- mapped files and memory regions;
- borrowing iterators over non-`Copy` elements;
- disjoint mutable subviews;
- arena and region projections;
- FFI-backed storage;
- DMA and freestanding memory wrappers.

Without a general model, these APIs must copy, allocate, use callbacks only to constrain lifetimes, or become compiler-specific special cases.

## Relevant prior art

### Mojo

Mojo treats origins as symbolic compile-time values. They identify the values or subobjects whose lifetimes govern a reference and are erased before normal code generation. Mojo supports field/interior origins, origin unions, and subtree relationships; ordinary code usually relies on inference while lower-level APIs can state relationships explicitly.

Useful lesson for Kero: keep the algebra in the compiler, not in everyday source.

Reference: <https://github.com/modular/modular/blob/main/mojo/proposals/origin-design.md>

### Swift

Swift's nonescapable values, `Span`, `Ref`, `MutableRef`, and 2026 `Iterable` work separate a normal value-oriented language from zero-cost lifetime-dependent library APIs. `Ref` is a copyable shared borrow; `MutableRef` is a noncopyable exclusive borrow. Lifetime dependency annotations are intended mainly for the APIs that construct or return such values rather than ordinary callers.

The `Iterable` proposal is particularly relevant: borrowing iteration can yield spans whose lifetime depends on an iterator or the source collection, allowing noncopyable elements without reference counting or hidden copies.

References:
- <https://github.com/swiftlang/swift-evolution/blob/main/proposals/0446-non-escapable.md>
- <https://github.com/swiftlang/swift-evolution/blob/main/proposals/0519-ref-mutableref-types.md>
- <https://github.com/swiftlang/swift-evolution/blob/main/proposals/0516-borrowing-sequence.md>

### Hylo

Hylo makes projections a central access concept. A projection exposes an object owned elsewhere and may project one or multiple inputs; the projected inputs are correspondingly inaccessible or immutable for the projection's lifetime. This obtains reference-like zero-copy behavior without making lifetime parameters part of normal source.

Useful lesson for Kero: distinguish temporary access/projection semantics from first-class stored view values.

References:
- <https://hylo-lang.org/introduction/>
- <https://hylo-lang.org/docs/reference/specification/>

### Rust / Polonius

Polonius Alpha moves more borrow reasoning into a flow-sensitive compiler analysis and accepts valid programs that the previous NLL analysis rejected because it treated some branch relationships too conservatively.

Useful lesson for Kero: spend compiler complexity to remove source restructuring rather than expose that complexity as lifetime syntax.

Reference: <https://blog.rust-lang.org/2026/08/04/enabling-polonius-alpha-on-nighty/>

## Semantic model

### Dependency sets

Every checked Kero value has an internal dependency set:

```text
Deps(value) = {zero or more provenance anchors}
```

An owning value with no non-owning content normally has an empty dependency set. A direct projection, `Ref`, `Span`, or aggregate containing a dependent value carries one or more anchors.

An anchor is a compiler identity for a storage owner or a source place whose continued validity is required by the dependent value. It is not a runtime pointer, lifetime number, or user-visible region object.

Examples:

```text
let name = user.name_as_str()
# Deps(name) = { user }

let pair = PairView { left: a.as_span(), right: b.as_span() }
# Deps(pair) = { a, b }
```

Dependency sets are compile-time only. They are used for borrow checking, escape checking, diagnostics, API metadata, and optimization facts, then erased when no longer needed.

### Aggregate propagation

Dependency propagation should be structural and uniform:

- a tuple contains the union of its elements' dependencies;
- a struct/enum contains the union of its live fields/payloads;
- `Optional[T]` and `Result[T, E]` preserve dependencies of active values;
- `Box[T]`, `List[T]`, and other owning containers do **not** erase dependencies merely because the wrapper owns its storage;
- a closure environment contains the dependencies of captured view values;
- a copy of a shared dependent value preserves the same dependency set.

This generalizes the rule Kero already uses for aggregates containing `Str` and `Span[T]`.

### Projection access versus stored views

Kero should distinguish two related concepts.

A **projection** is temporary shared or exclusive access to storage owned elsewhere. Existing `borrow T` and `mut T` semantics cover this well and should remain the common surface.

A **view value** is a small first-class value that stores access information so it can be placed in another value, returned through generic code, or advanced by an iterator. Standard primitives should provide this capability without allocation or reference counting.

Proposed foundational types:

```text
Ref[T]       # copyable shared view of one T
MutRef[T]    # affine exclusive view of one T
Span[T]      # copyable shared contiguous view
MutSpan[T]   # affine exclusive contiguous view (name provisional)
```

These are not ownership models. They are ordinary zero-cost view values whose dependency metadata is compiler-tracked.

`Ref[T]` can be built from a shared projection; `MutRef[T]` from an exclusive projection. Copying `Ref[T]` copies only the small view representation and extends the same source dependency; it never clones `T` or increments a reference count. `MutRef[T]` and `MutSpan[T]` are affine because exclusive access cannot be duplicated.

Direct APIs should still prefer projections when a wrapper adds no value:

```text
fn first(items: Span[T]) -> borrow T?:
    items.get(0)
```

A library type that must store the relationship can use view values:

```text
struct Cursor[T]:
    items: Span[T]
    index: Int

struct NodeView[T]:
    node: Ref[Node[T]]
    depth: Int
```

No special `view struct` syntax is required if dependency propagation is a property of values rather than a second family of aggregates.

### Public dependency contracts

Most public dependencies should remain inferred.

The existing cases stay annotation-free:

```text
fn first(items: Span[T]) -> borrow T?:
    ...

fn User.name(self) -> Str:
    ...
```

When a return can depend on multiple provenance-carrying inputs, source should state the finite source set rather than introduce arbitrary lifetime variables.

Candidate syntax:

```text
fn choose(a: Span[T], b: Span[T], left: Bool) -> Span[T] from a, b:
    if left:
        a
    else:
        b
```

The `from` clause is a research candidate, not committed grammar. Its intended properties are:

- it names source parameters/`self`, not abstract lifetime variables;
- it means the returned value's dependency set is a subset of the listed sources;
- the compiler verifies the body against the declaration;
- it has no runtime representation;
- it is omitted when one source is uniquely inferable;
- tooling can render the inferred clause even when source omits it;
- a future field-sensitive form may permit place paths such as `from self.storage` where that materially improves alias precision.

This keeps advanced contracts explicit without turning every type into `T<'a>`.

### Static and untracked storage

Static storage can produce dependent views with an empty/immortal dependency requirement. Raw foreign or externally managed storage must not pretend to be statically safe merely because it has an address.

An unsafe primitive may attach a checked Kero view to external storage only after the wrapper states the required validity, alignment, initialization, access, and dependency obligations. The exact API should be designed together with FFI and raw-pointer provenance.

## Borrow checker direction

Kero should explicitly require flow-sensitive loan/dependency analysis on the CFG.

The checker should track:

- projection introduction;
- source dependency set;
- shared versus exclusive access;
- field/place disjointness;
- last use on each path;
- reborrows;
- move/drop of owners;
- escape of dependent values;
- invalidation/conflicting mutation;
- joins across branches and loops.

A source-level lifetime annotation is not a substitute for this analysis.

Diagnostics should continue to name:

1. the source/projection origin;
2. the last live use;
3. the conflicting move/mutation/drop;
4. the dependency path when nested through an aggregate;
5. one local repair when possible.

## Interior storage

The first implementation may conservatively treat a view into container-owned interior storage as depending on the owning storage field as a whole. Last-use analysis already permits mutation after the view's final use.

Example:

```text
let first = list.get(0)?
use(first)
list.push(value)  # valid: first's dependency ended at use(first)
```

Kero should not immediately copy Mojo's full interior-origin algebra into source. If real workloads show excessive rejection, the compiler can later add finer interior dependency domains and selective invalidation while keeping the ordinary source contract unchanged.

## Borrowing iteration

The eventual generic iteration design should be co-designed with dependent values and associated types rather than freezing a conventional `Iterator[T]` model first.

A promising direction is chunk/span-oriented borrowing iteration:

```text
protocol Iterable:
    type Element
    type Iterator

    fn iter(self) -> Iterator
```

Conceptually, a borrowing iterator may yield a `Span[Element]`/`MutSpan[Element]` chunk whose dependency is tied either to the source collection or to the mutable iterator until its next advance.

Benefits:

- non-`Copy` elements need not move or clone;
- contiguous containers can expose direct spans;
- generated sequences can store temporary output in the iterator;
- bounds/borrow checks can be amortized across chunks;
- vectorization and accelerator lowering have a natural data unit;
- ordinary `for` syntax can still iterate elements rather than exposing chunks to application code.

This raises associated types from a low-priority abstraction feature to an important post-v0 dependency of generic zero-copy iteration.

## Interaction with shared ownership

A future `Shared[T]` may safely vend a `Ref[T]` tied to one live shared-owner handle. The compiler can extend that handle's lifetime while dependent refs remain live; copying a `Ref` need not increment the reference count. This preserves explicit RC at `Shared` construction/copy boundaries while keeping temporary borrows cheap.

Cross-task transfer of dependent values remains a later concurrency question and must respect `Send`/`Sync`, executor ownership, and the source anchors' transfer rules.

## KIR and API metadata

Before borrow checking, semantic IR must represent dependency sets and projection access modes. After verification, ordinary machine lowering should not retain abstract lifetime values.

Validated KIR/API metadata should preserve only facts needed by downstream consumers, such as:

- no-alias/exclusive access conclusions;
- source-to-result dependency contracts for callable boundaries;
- view escape constraints needed by cross-module checking;
- source origins for diagnostics;
- explicit unsafe assumptions used to construct views.

Dependency identities must never become a runtime ABI component by accident.

## Acceptance corpus

Do not stabilize the generalized model until all of these work without copies, RC, boxing, or arbitrary source restructuring:

1. `choose(a, b)` returning a shared view from either input;
2. a user-defined matrix view containing a `Span`;
3. a parser cursor returning token/text projections;
4. a `List` element borrow followed by mutation after last use;
5. two disjoint mutable subviews from one buffer;
6. a borrowing iterator over move-only elements;
7. a generated iterator whose yielded span depends on iterator scratch storage;
8. a view carried through `Optional`, `Result`, a tuple, and a user struct;
9. a `Shared[T]` borrow whose source handle is kept alive without extra RC per borrow;
10. an FFI/raw-pointer safe wrapper that re-establishes provenance through one audited unsafe boundary.

For each case compare equivalent safe Rust, Mojo, Swift where available, and Kero on source annotations, restructuring, runtime operations, and generated code.

## Decisions to keep open

- exact `from` syntax;
- whether `MutSpan` is a distinct first-class type or an access-qualified span value;
- whether direct `borrow T` values may eventually be stored as fields or whether stored relationships always use `Ref[T]`/`MutRef[T]`;
- associated-type syntax and the final borrowing-iteration protocol;
- field/interior selective invalidation;
- raw-pointer provenance and external-storage attachment APIs.

The semantic dependency model should be settled before choosing these surface spellings.