# Dependent values, references, and projections

Status: greenfield design candidate. The language is unstable; this document intentionally ignores compatibility with the current preview where a cleaner model is available.

## Decision

Kero should not make lifetime parameters, origin variables, or `borrow T` types part of ordinary source.

Instead, use one model with three layers:

1. **owned values** — normal locals, fields, parameters received with `owned`, and return values;
2. **temporary accesses** — shared access by default and `mut` exclusive access, tracked by the checker but not represented as first-class source types;
3. **dependent view values** — ordinary zero-cost types such as `Ref[T]`, `MutRef[T]`, `Span[T]`, and `MutSpan[T]` whose validity depends on one or more storage anchors.

The compiler tracks the dependency of every value structurally. User-defined structs/enums may freely contain dependent values. `Str` and `Span[T]` must not remain privileged exceptions.

The intended rule is:

> Access is temporary. A value that must carry access becomes an explicit view value. Dependency proof remains compiler-inferred unless an API boundary is genuinely ambiguous or opaque.

This combines the strongest parts of Mojo origins, Swift lifetime-dependent nonescaping values and references, Hylo projections, and Rust's increasingly flow-sensitive borrow analysis without importing Rust-style lifetime syntax into normal code.

## Why change the current model

The current preview has a useful v0 restriction: borrowed returns may come from `self` or one uniquely identifiable provenance-carrying input, while `Str` and `Span[T]` are compiler-known stored-view exceptions.

That is safe but creates a long-term abstraction ceiling:

- user libraries cannot define first-class zero-copy views on equal footing with the standard library;
- generic containers of views need compiler knowledge;
- borrowing iterators and cursors become awkward or callback-only;
- multiple-source view APIs cannot be represented naturally;
- FFI, arenas, packet parsers, page tables, matrices, tensors, mapped files, DMA buffers, and custom smart-pointer-like abstractions eventually require special cases;
- `borrow T` and a separate family of stored view types create two concepts for one underlying relationship.

Kero is early enough to remove this split rather than preserve it for compatibility.

## Prior art

### Mojo

Mojo origins are symbolic compile-time values that describe what storage a reference depends on and whether that access is mutable. Origin unions let a returned reference depend on multiple inputs. Most origins are inferred; lower-level APIs can expose the relationship explicitly.

Useful lesson: dependency algebra belongs primarily in the compiler and interface metadata.

### Swift

Swift's recent ownership work converges on first-class `Ref` / `MutableRef`, `Span`, nonescapable values, and explicit lifetime-dependency contracts where needed. The references are zero-cost values whose lifetime is tied to their source rather than reference-counted objects.

Useful lesson: a value-oriented language can expose composable safe references without making lifetime parameters the normal type vocabulary.

### Hylo

Hylo treats a projection as temporary access to an object owned elsewhere. A mutable projection excludes all competing access for its lifetime; immutable projections prevent mutation. Projections can depend on multiple source objects and need no user-written lifetime variables.

Useful lesson: separate **access/projection** from **stored reference value**.

### Rust

Polonius Alpha moves more lifetime-outlives reasoning into flow-sensitive compiler analysis. Rust's 2026 “Beyond the `&`” work is also explicitly trying to give user-defined pointer/reference abstractions reborrowing, field projection, method receivers, and in-place initialization that built-in `&` currently receives specially.

Useful lesson: design user-defined projections/reborrowing into Kero before built-in references become an unfixable privileged island.

## Semantic nucleus

### Storage anchors

The checker models storage objects with stable compile-time identities while they are alive. A dependency anchor denotes storage whose validity or exclusive-access state constrains another value.

An anchor is not a runtime lifetime object, region number, or pointer tag in the ordinary ABI.

### Dependency sets

Every checked value has an internal dependency set:

```text
Deps(value) = { zero or more anchors }
```

Examples:

```text
let name = user.name_str()
# Deps(name) = { user.storage }

let pair = PairView {
    left: a.span(),
    right: b.span(),
}
# Deps(pair) = { a.storage, b.storage }
```

An ordinary fully owning value normally has an empty set. A `Ref`, `Span`, or aggregate containing them carries one or more anchors.

The dependency set participates in borrow checking, escape checking, API fingerprints, diagnostics, and optimization facts. It does not become a normal runtime field.

### Structural propagation

Dependency propagation is uniform:

- tuple: union of element dependencies;
- struct: union of live field dependencies;
- enum: dependencies of the active payload;
- `Optional[T]`: dependency of contained `T` when present;
- `Result[T, E]`: dependency of the active variant;
- `List[T]`, `Box[T]`, or another owning wrapper: does **not** erase dependency of contained values;
- closure: dependencies of captured dependent values;
- copy of a shared dependent value: preserves the same dependencies.

A user-defined aggregate requires no `view struct` modifier. It becomes dependent because of the values it contains.

### Access modes are not reference types

Function parameters keep the useful Kero convention:

```text
fn inspect(data: Buffer):            # temporary shared access
fn clear(mut data: Buffer):          # temporary exclusive access
fn store(owned data: Buffer):        # ownership transfer
```

The unmarked parameter convention means read-only access for the duration required by the call. `mut` means exclusive access. `owned` means the callee receives ownership.

These are **access/ownership conventions**, not type constructors. A parameter `data: Buffer` does not have a hidden `Borrow[Buffer]` type.

Local field/index/member operations likewise operate on places and temporary accesses. The checker can reborrow and end accesses at last use without manufacturing a user-visible reference object.

### First-class dependent view values

When access must be stored, returned, composed through generic code, or advanced by an iterator, it becomes an explicit value.

Foundational standard types:

```text
Ref[T]       # copyable shared view of one T
MutRef[T]    # affine exclusive view of one T
Span[T]      # copyable shared contiguous view
MutSpan[T]   # affine exclusive contiguous view
```

Properties:

- no allocation;
- no implicit RC;
- no hidden clone of `T`;
- dependency metadata is compile-time only;
- shared view values may be copied when their representation permits it;
- exclusive view values are affine and cannot be duplicated;
- dropping a view ends its access but does not destroy the target;
- view access cannot outlive its dependency anchors.

The exact ABI representation is implementation-defined subject to layout/FFI promises; ordinary implementations will typically be pointer-sized (`Ref`) or pointer-plus-length (`Span`).

### Remove `borrow T` from public type syntax

A direct borrowed return should use a first-class view type rather than a second pseudo-type family.

Preferred:

```text
fn first(items: Span[T]) -> Optional[Ref[T]]:
    items.get(0)

fn User.name(self) -> Str:
    self.name.as_str()
```

Not preferred:

```text
# proposed removal
fn first(items: Span[T]) -> borrow T?:
```

This has several benefits:

- one representation for returned/stored/shared references;
- generic APIs can name the type;
- user structs may contain references without special grammar;
- protocol associated types can be references;
- diagnostics can distinguish a temporary access from a first-class dependent value;
- no need for compiler-blessed `Str`/`Span` exceptions.

### Forming references

Surface syntax is still open, but the semantic operations should be explicit.

Candidates:

```text
let r = ref value
let m = ref mut value
```

or library-looking constructors with compiler-known semantics:

```text
let r = Ref.of(value)
let m = MutRef.of(mut value)
```

The first form is shorter and makes reference formation visually distinct from an arbitrary constructor. The second minimizes grammar. The decision should be made from corpus ergonomics; the semantics are the same.

A reference-forming operation creates no allocation and cannot silently clone the target.

## Projection model

Kero should define **places and projections** explicitly in the abstract machine.

A place identifies a storage location or subobject. Field access, indexing, dereference-like view access, and selected library accessors may project one place into another.

The compiler tracks:

- source anchor(s);
- access mode (shared/exclusive);
- subobject path when useful;
- disjointness facts;
- last use;
- invalidating operations;
- reborrows;
- escape through a dependent value.

### Built-in projection ergonomics

`Ref[T]` and `MutRef[T]` should behave as first-class language-supported view types for method/field/index access without requiring manual `.value` at every read.

A shared `Ref[T]` permits shared projection of `T`. A `MutRef[T]` permits shared or exclusive projection, with exclusivity tracked normally.

This is not implicit ownership conversion: accessing through a reference never moves the target.

### User-defined projections

Do not permanently give built-in references capabilities that user-defined view/pointer abstractions can never obtain.

Kero should reserve a design lane for safe, compiler-checked user-defined projection/reborrow abstractions needed by:

- pinned/nonmovable views;
- lock guards;
- arena references;
- FFI object references;
- MMIO/register wrappers;
- shared-owner borrows;
- custom slices/strides/matrix views;
- future address-space-specific references.

Two implementation directions should be prototyped:

1. a restricted `Project` / `ProjectMut` protocol that exposes a checked target and dependency relation;
2. yielding/projecting accessors that produce a temporary place rather than an ordinary return value.

Do **not** stabilize automatic user-defined dereference until the language can guarantee that field/method syntax does not hide unacceptable allocation, trapping, blocking, or surprising side effects.

A user-defined projection mechanism should be more constrained than an arbitrary function call.

## Public dependency contracts

### Concrete functions

For a function body visible to the compiler, infer the result dependency set and record it in typed interface metadata.

Simple APIs remain annotation-free:

```text
fn head(items: Span[T]) -> Optional[Ref[T]]:
    ...
```

The compiler records that the returned reference depends on `items`.

### Multiple possible sources

A concrete implementation can infer a union:

```text
fn choose(a: Span[T], b: Span[T], left: Bool) -> Span[T]:
    if left:
        a
    else:
        b
```

The interface metadata records `result depends on {a, b}`. The caller keeps both anchors valid while the result is live.

Ordinary source should not require an annotation merely because the dependency set contains more than one input.

### Opaque declarations and protocol requirements

When there is no body from which to infer the relationship, source needs a compact dependency contract.

Candidate spelling:

```text
protocol BufferView[T]:
    fn slice(self, range: Range[Int]) -> Span[T] from self

fn foreign_pick(a: Str, b: Str, flag: Bool) -> Str from a, b
```

`from` means the result dependency set is a subset of the listed parameters/`self`.

Properties:

- names source parameters or `self`, not abstract lifetime variables;
- verified against bodies when a body exists;
- emitted in API metadata regardless of source omission/inference;
- no runtime representation;
- may later support field paths if whole-parameter anchoring rejects real programs unnecessarily.

Avoid generic `'a`, `'b` lifetime parameters unless evidence shows dependency sets cannot express a required safe abstraction.

## Flow-sensitive checker

The checker should be designed for flow sensitivity from the start rather than intentionally reproducing earlier borrow-checker limitations.

Track at least:

- loan/access introduction;
- source dependency set;
- shared versus exclusive mode;
- path-sensitive last use;
- control-flow joins;
- reborrowing;
- field/tuple disjointness;
- checked dynamic splitting;
- moves/drops of owners;
- mutation that invalidates interior storage;
- escape through first-class dependent values;
- closure capture/escape;
- loop-carried dependencies.

A source annotation must never be used as a substitute for a proof the checker could reasonably perform.

Diagnostics should identify:

1. where the access/reference originated;
2. which owner/storage it depends on;
3. its final live use on the relevant path;
4. the conflicting move, mutation, drop, or second exclusive access;
5. the dependency path through an aggregate when relevant;
6. one local repair when possible.

## Interior storage and invalidation

A view into container interior storage initially depends on the owning storage as a whole unless the compiler/library contract proves finer stability.

```text
let first = list.get(0)?
use(first)
list.push(value)  # valid after first's last use
```

For APIs with stable-address or segmented storage, the library may eventually expose a more precise projection/stability contract. Do not put a complex interior-origin algebra into everyday source before workloads require it.

## Disjoint mutation

Safe code needs a general way to derive multiple exclusive subviews from one exclusive access.

`split_at_mut`, matrix tiling, structure-of-arrays partitioning, packet splitting, and parallel slices should all use the same primitive idea: one audited operation establishes disjoint projected places and returns affine exclusive views.

The compiler must not accept overlapping mutable references merely because an unsafe library claims a type is small or copyable.

## Borrowing iteration

Do not freeze iteration around an owning `Iterator[T]` model before dependent values are implemented.

Associated types and borrowing iteration should become an early post-core priority.

The language should support iterators whose yielded value depends on:

- the original collection;
- the iterator's own scratch/storage until the next advance;
- a disjoint mutable partition.

Chunk/span-oriented iteration is especially valuable:

```text
protocol Iterable:
    type Element
    type Iterator
    fn iter(self) -> Iterator
```

A low-level iterator may expose `Span[Element]` or `MutSpan[Element]` batches while ordinary `for` syntax still presents element-level access.

Benefits include zero-copy iteration of affine values, fewer bounds checks, better vectorization, and natural accelerator/data-parallel lowering.

## Shared ownership

A future explicit `Shared[T]` can vend a dependent `Ref[T]` whose anchor includes one live shared-owner handle.

Temporary references should not increment/decrement the reference count individually. The checker extends the relevant `Shared` handle's lifetime while dependent refs remain live.

Copying `Shared[T]` remains an explicit ownership/runtime-cost operation; copying `Ref[T]` does not become hidden RC.

## Raw pointers are separate

`Ref`/`MutRef` are safe dependent view values. `RawPtr[T]` is an unsafe pointer capability and must not be treated as a reference with checking disabled.

Raw-pointer design must define provenance, initialization, alignment, bounds, address exposure, volatile access, and address spaces separately. A safe `Ref` may be constructed from raw storage only through an audited unsafe operation that re-establishes those invariants and attaches a valid dependency contract.

## KIR/compiler representation

Semantic IR should represent:

- storage/place identities;
- access mode;
- dependency sets;
- projection paths;
- reborrows;
- escape class;
- disjointness facts;
- unsafe assumptions.

After verification, abstract dependency identities erase before ordinary backend lowering. Only optimization/ABI-relevant conclusions survive, such as noalias facts and explicit pointer/address-space semantics.

Cross-module API metadata must preserve source-to-result dependency contracts so separate compilation cannot weaken safety.

## Acceptance corpus

Do not stabilize this model until it handles all of these without hidden copies, RC, boxing, or arbitrary source restructuring:

1. a `Ref[T]` returned from one input;
2. a return whose dependency is the union of two inputs;
3. a user-defined matrix/tensor view containing spans;
4. a parser cursor carrying source text references;
5. a reference through `Optional`, `Result`, tuples, enums, and nested structs;
6. list element access followed by mutation after last use;
7. two safe disjoint `MutSpan` values;
8. borrowing iteration over non-`Copy` values;
9. an iterator yielding scratch-backed spans valid only until advance;
10. a `Shared[T]` temporary borrow with no per-borrow RC;
11. an arena reference;
12. an FFI reference with a non-Kero owner;
13. a pinned or nonmovable wrapper;
14. an MMIO/register wrapper that cannot be mistaken for ordinary memory.

For each workload compare Kero with current Rust, Mojo, Swift, and Hylo where applicable on source annotations, source restructuring, generated code, allocation/RC operations, and diagnostics.

## Current recommended surface direction

Adopt semantically now:

- temporary shared/exclusive accesses rather than general `borrow T` values;
- `Ref[T]`, `MutRef[T]`, `Span[T]`, `MutSpan[T]` as first-class dependent values;
- structural dependency propagation through arbitrary user types;
- inferred multi-source dependencies for concrete bodies;
- explicit `from ...` only for opaque/API contracts when needed;
- flow-sensitive last-use/reborrow analysis;
- a first-class semantic notion of places/projections.

Remove from the long-term design:

- compiler-exclusive `Str`/`Span` stored-view exceptions;
- the rule that a returned view may depend on only one input;
- `borrow T` as a public return/type constructor;
- any assumption that owning wrappers erase nested view dependency;
- an architecture where built-in references can project/reborrow but user abstractions can never participate.

Keep syntax open until corpus testing:

- `ref x` versus `Ref.of(x)`;
- `ref mut x` versus `MutRef.of(mut x)`;
- exact user-defined projection declaration/protocol syntax;
- whether `MutSpan` is the final name;
- field-sensitive `from` paths.

The semantic model should be implemented and exercised before those spellings are frozen.
