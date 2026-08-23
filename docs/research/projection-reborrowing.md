# User-defined projection and reborrowing

Status: **active vNext semantic direction; surface syntax remains experimental**.

This document addresses a critical acceptance criterion for Kero's dependent-value model: ordinary user-defined abstractions must be able to expose zero-copy shared/exclusive access without becoming second-class relative to compiler-known references and spans.

## Decision summary

1. Kero's semantic unit is a **place projection**, not a pointer conversion.
2. Built-in field/index projection and user-defined direct projection use the same place/access/dependency model.
3. A direct projection computes a target place from one or more source places; it does not create an independent owned value.
4. Direct projections are **access-polymorphic where valid**: shared use yields shared access; an exclusive use can yield exclusive access when the source capability permits it.
5. A projected place can remain ephemeral or be materialized as a first-class dependent value with `ref` / `ref mut` (working syntax).
6. Direct projection is deliberately effect-restricted: no allocation, blocking, suspension, dynamic lock acquisition, arbitrary user callbacks, or post-access cleanup may be hidden behind ordinary projection syntax.
7. Bounds/validity checks may trap unless the projection is statically proven or a checked projection API is used; `@no_trap` callers require proof/checked forms.
8. Access that needs setup/teardown uses an explicit **guard/handle** or scoped callback, not a core yielding-accessor coroutine.
9. Kero does not initially provide arbitrary implicit dereference chains. A user-defined wrapper exposes an explicit projection property/function such as `.target`/`.view` unless later corpus evidence justifies one transparent projection level.
10. Reborrowing of first-class exclusive views is automatic and last-use scoped. A shorter exclusive use does not consume the original capability.
11. `let`/`var` binding replacement is distinct from exercising an embedded exclusive access capability. An immutable binding holding `MutRef[T]` may still create a temporary exclusive projection of its target; the checker prevents overlapping uses of that capability.
12. User-defined dependent aggregates participate structurally: dependencies/provenance are not privileged to `Ref`/`Span`.
13. Multi-source projections carry the union of candidate dependencies; exclusive multi-source projection conservatively blocks conflicting use of every source that might be selected until the projected access ends.
14. Projection declarations are definition-checked and lower to explicit KIR place/projection operations.
15. Exact source declaration syntax and whether a public `Reborrow` protocol exists remain open until a prototype validates ergonomics.

## Why this feature is foundational

Rust's 2026 “Beyond the `&`” project explicitly identifies three capabilities built-in references historically had that user pointer abstractions could not reproduce cleanly:

- automatic reborrowing;
- field projection;
- in-place initialization.

The affected use cases include Linux-kernel smart pointers, `Ref`/`RefMut` guards, FFI wrappers, custom pointers, and initialization through `MaybeUninit`.

Kero should not stabilize a memory model in which `Ref[T]` and `MutRef[T]` are permanently magical types that libraries can only approximate.

Hylo demonstrates the cleaner conceptual basis: a projection denotes an object/place and can project one or several source objects; immutable projections hold sources immutable and mutable projections make the relevant source inaccessible for the projection lifetime.

Swift's yielding accessors demonstrate the cases where simple value-returning get/set APIs are insufficient, but they also introduce coroutine setup/resumption semantics. Kero should distinguish direct place projection from those scoped-access cases rather than making every projection a coroutine.

## 1. Places, not pointer wrappers

A projection maps source place(s) to a target place.

Examples:

```text
record.header.length
items[i]
ref_value.target
matrix.row(i)
```

A projection can be implemented as pointer arithmetic on conventional hardware, but its source semantics are:

```text
source place(s) + projection path -> target place
```

This allows the compiler to reason about:

- disjointness;
- dependencies;
- access mode;
- bounds;
- initialization;
- relocation/address stability;
- provenance.

The projection result is not inherently an owned pointer-shaped runtime object.

## 2. Direct projection declaration

Working conceptual syntax:

```text
project fn item(self, index: USize) -> Element:
    self.storage[index]
```

or property-like:

```text
project target(self) -> T:
    self.inner
```

The exact syntax is not frozen.

A `project` body returns/identifies a **place expression**, not an independent `T` value.

The compiler checks all return paths to establish:

- which input places can be projected;
- shared/exclusive capability availability;
- dependency set;
- alignment/validity;
- potential trap conditions;
- absence of forbidden hidden effects.

## 3. Access mode follows the use

The same direct projection should not require duplicated read/write accessor declarations when the underlying target naturally supports both.

Conceptually:

```text
let r = wrapper.target        # shared access/read use
wrapper.target = value        # exclusive target use if permitted
let p = ref wrapper.target    # first-class shared dependent view
let m = ref mut wrapper.target# first-class exclusive dependent view
```

If the wrapper/source only has shared authority, exclusive use is rejected.

If projection logic differs materially between shared and exclusive access, the type may expose separate named projections or an explicitly specialized projection implementation. Do not make every property define a six-accessor matrix.

## 4. Direct projection effect restrictions

Ordinary field/index/property-looking access must not hide major runtime behavior.

A direct projection may perform:

- arithmetic needed to identify a target place;
- tag/branch selection among source places;
- bounds/alignment checks;
- calls to other direct projection operations;
- compile-time/constant metadata queries.

It may not silently:

- allocate;
- acquire a lock;
- perform blocking I/O;
- suspend;
- spawn work;
- invoke arbitrary user callbacks;
- establish a dynamic borrow requiring later release;
- execute arbitrary cleanup after the caller finishes the access.

This restriction is stronger than a general computed property method and is intentional. Projection syntax promises place-like cost/behavior.

## 5. Checked versus trapping projection

Array-style indexing commonly has a bounds check and traps on invalid index:

```text
items[i]
```

A user direct projection may similarly have a compiler-visible trap condition.

Checked APIs remain ordinary named operations:

```text
items.get(i) -> Ref[T]?
matrix.try_cell(row, col) -> Ref[T]?
```

A `@no_trap` context can use direct projection only when the compiler proves the precondition; otherwise it must use the checked form.

Projection does not need to be `@no_trap` universally to remain zero-allocation/place-like.

## 6. First-class materialization

An ephemeral projection is enough for many operations:

```text
print(record.header.length)
record.header.length = n
```

When code must store/return/pass the access as a value, use reference formation:

```text
let length_ref = ref record.header.length
let length_mut = ref mut record.header.length
```

The resulting `Ref`/`MutRef` dependency is inferred from the projection source.

This keeps ordinary source quiet and makes first-class access materialization explicit.

## 7. Reborrowing exclusive views

A `MutRef[T]`/`MutSpan[T]` represents an affine exclusive capability, but a temporary use should not consume it.

Conceptually:

```text
let r: MutRef[T] = ...
mutate_target(r)       # temporary exclusive reborrow
mutate_target(r)       # valid after prior reborrow ends
```

The compiler forms a shorter-lived exclusive access derived from `r` for each use.

The original view cannot itself be exercised in a conflicting way until that reborrow's last use.

This is automatic because requiring `.reborrow()` at every call would recreate a known Rust ergonomics gap.

## 8. `let` does not erase exclusive authority

Binding mutability and referent access are distinct.

```text
let r: MutRef[Counter] = ...
r.target.value += 1
```

This is valid even though `r` cannot be replaced/reassigned.

The mutation is to the projected target, not to the `r` binding.

However, the compiler treats exercising `r`'s exclusive capability as an exclusive **capability use**. It cannot be duplicated merely because multiple code paths have shared read access to the handle representation.

For example, code cannot derive two overlapping mutable target projections from the same `MutRef` and use them concurrently.

This rule must be explicit in the abstract machine/KIR: exclusive target authority is a linear/access capability stored in the value, not ordinary immutable metadata.

## 9. Shared aliases to exclusive-capability handles

A shared borrow of the *representation* of an exclusive-capability value does not automatically grant unrestricted simultaneous mutation of the target.

Operations are classified by whether they:

- inspect handle metadata only;
- create shared target projection;
- exercise exclusive target projection;
- consume/transfer the handle.

The checker tracks conflicts against the capability sub-place even if the outer binding itself is not mutated.

This is important for types such as:

```text
struct Cursor[T]:
    data: MutSpan[T]
    position: USize
```

A read of `position` need not consume/exclusively exercise `data`, while a mutable item projection does.

## 10. Structural dependent aggregates

User-defined values can contain `Ref`, `MutRef`, `Span`, `MutSpan`, or other dependent values.

The compiler records dependencies structurally through fields/variants.

Example:

```text
struct Window[T]:
    data: MutSpan[T]
    start: USize
    count: USize
```

`Window[T]` is not a second-class “reference type.” It is an ordinary affine struct whose dependency/access metadata includes the exclusive span field.

Methods/projections can expose a narrower subspan without compiler-special lifetime syntax.

## 11. Direct user projection through dependent aggregates

A window can expose:

```text
project fn item(self, i: USize) -> T:
    self.data[self.start + i]
```

The compiler derives that the target depends on `self.data`'s anchor.

Shared use of the projection creates shared access to the element.

Exclusive use exercises/reborrows the embedded exclusive capability and creates an exclusive element access.

No custom lifetime parameter is needed.

## 12. Multi-source projections

A direct projection may choose among multiple source places:

```text
project fn choose(a: Ref[T], b: Ref[T], left: Bool) -> T:
    if left:
        a.target
    else:
        b.target
```

The projected result's dependency set is the union `{a, b}` at an opaque boundary unless the compiler retains path-sensitive refinement internally.

For exclusive candidate sources, the conservative rule is that all candidate exclusive capabilities are unavailable for conflicting use while the projected mutable access exists, unless the checker proves a narrower source on the chosen control-flow path.

This favors sound local reasoning over a complex symbolic lifetime language.

## 13. Disjoint projections

Projections to statically disjoint places can coexist.

```text
let a = ref mut pair.left
let b = ref mut pair.right
```

is valid because the field places are disjoint.

For dynamic indexing, checked splitting APIs can prove disjointness:

```text
let (left, right) = span.split_at_mut(mid)?
```

or equivalent.

User projection declarations preserve/provide place paths so the checker can retain disjointness rather than collapsing everything to “borrowed whole object.”

## 14. Projection of smart pointers/guards

A user wrapper that already owns a stable access right can expose a direct target projection:

```text
struct ForeignRef[T]:
    raw: RawPtr[T]
    owner: Ref[ForeignOwner]

project target(self) -> T:
    unsafe audited projection from raw, dependent on owner
```

The unsafe implementation proves provenance/alignment/validity; safe clients get ordinary place access.

A dynamically checked borrow type should instead acquire its dynamic right first:

```text
let guard = cell.borrow_mut()?
guard.target.field = value
```

The `guard` destructor releases the dynamic borrow. `guard.target` itself is then a direct projection.

This is preferable to hiding dynamic borrow acquisition and later release inside property syntax.

## 15. Setup/teardown access uses guards or scoped callbacks

Some APIs genuinely need code before **and after** an access:

- lock acquisition/release;
- dynamic exclusivity token;
- map pin/unpin;
- foreign begin/end access;
- transaction scope.

Kero should not make direct projection a yield-once coroutine to cover these.

Use explicit guard ownership:

```text
let guard = mutex.lock()
guard.target.update()
```

or a scoped callback when non-escape is important:

```text
mutex.with_lock(fn(mut value):
    value.update()
)
```

Async setup/teardown uses explicit async scopes/guards with lexical async cleanup, not synchronous projection syntax.

This keeps access cost and lifetime machinery visible.

## 16. Why not Swift-style yielding accessors as the core

Swift's `yielding borrow` / `yielding mutate` solve real problems: zero-copy access to computed properties with code that resumes after the access ends.

For Kero, making them the normal projection mechanism would add:

- coroutine frames/ABI to property access;
- post-yield cleanup semantics;
- interaction with cancellation/suspension rules;
- a growing accessor vocabulary alongside get/set/borrow/mutate;
- harder `@no_alloc`/`@no_block` reasoning.

The guard/callback pattern expresses the setup/teardown cases directly, while simple projections remain true place computations.

A future scoped-yield function feature can still be considered if repeated APIs cannot be expressed ergonomically with guards/callbacks; it should not be required for the core memory model.

## 17. No arbitrary implicit dereference chain initially

Rust's `Deref` ergonomics are convenient but also affect method lookup/coercion and can hide a surprising amount of behavior.

Kero should initially require user pointer wrappers to expose a named projection:

```text
ptr.target.field
handle.view.field
```

rather than allowing unlimited implicit:

```text
ptr.field
```

through arbitrary user-defined dereference chains.

Built-in `Ref`/`MutRef` can have direct field/index ergonomics because their entire purpose is place access and their semantics are compiler-defined.

After real corpus testing, Kero may permit **one transparent direct projection** for types that explicitly opt in and satisfy strict no-effect/coherence constraints. Do not commit to this now.

## 18. Method receivers

Methods should be callable through projected places without materializing an explicit reference value when the receiver convention matches.

```text
wrapper.target.method()
```

The compiler selects method dispatch from the target's static type after projection.

User-defined wrapper methods themselves remain in the wrapper's namespace; Kero does not merge target methods into wrapper lookup through arbitrary implicit deref.

This avoids Rust/C++-style lookup surprises while retaining zero-cost access.

## 19. Projection and relocation

A projection can make the source storage's address/identity observably relevant for the projected access duration.

The checker prevents physical relocation/destruction of an anchor while dependent projections remain live.

A type can remain semantically ownership-transferable without `Relocatable`; result-place moves of ownership can pass addresses/storage handles rather than moving bytes.

Projection therefore composes with the relocation design rather than introducing a `Pin` wrapper.

## 20. Projection and unsafe code

Safe projection declarations may only return places whose dependency/provenance the compiler can establish from safe operations.

A projection based on raw pointers can be implemented in an `unsafe` block/declaration with machine-readable obligations:

- pointer provenance valid;
- target within bounds;
- alignment valid;
- target initialized/valid;
- shared/exclusive access rights established;
- dependency anchor outlives projection;
- address-space rules satisfied.

Once a safe wrapper discharges these obligations, clients use the projection without unsafe code.

## 21. Projection KIR

KIR should have an explicit place/projection representation rather than lowering immediately to raw pointers.

A projection node records:

- source place(s)/anchor set;
- projection path or safe custom projection function;
- target type;
- shared/exclusive capability;
- disjointness facts;
- bounds/alignment proof or check;
- provenance transformation;
- trap possibility;
- source map.

First-class `Ref`/`MutRef` creation is a separate operation that materializes a dependent view from the target place.

This gives optimization and sanitizers enough information to preserve ownership facts.

## 22. Reborrow implementation surface remains open

The semantic requirement is automatic shorter-lived derived access for exclusive view values.

Possible implementation/source mechanisms include:

- a compiler-internal capability operation for fundamental dependent values;
- a compiler-derivable `Reborrow` protocol for structurally suitable user types;
- a restricted user implementation whose body is itself a direct projection;
- associated shared/mutable reborrow result types for advanced wrappers.

Do not freeze a public protocol until examples show what result-type flexibility is actually required.

In particular, avoid adding a large `Reborrow`, `Deref`, `DerefMut`, `Receiver`, `Project`, `ProjectMut` protocol family merely to mirror Rust's historical decomposition.

## 23. Prototype corpus required before syntax freeze

Test at least:

1. `Ref[T]` field/index projection;
2. `MutRef[T]` automatic sequential reborrowing;
3. immutable binding holding `MutRef[T]` mutating the target safely;
4. attempted overlapping mutable target projections rejected;
5. struct containing `MutSpan[T]` projecting one element;
6. two disjoint struct field projections coexisting;
7. dynamic disjoint slice split;
8. multi-source shared projection;
9. multi-source exclusive projection with conservative source blocking;
10. foreign smart reference exposing target through unsafe implementation;
11. dynamically checked guard + direct target projection;
12. mutex callback/scoped access without yielding accessors;
13. matrix row/column/tile projections;
14. parser cursor returning dependent token/source views;
15. intrusive list node projection with non-relocatable storage;
16. method call through projected target;
17. `@no_alloc` and `@no_trap` projection diagnostics;
18. agent diagnostics/fixits when explicit `.target` is missing.

## Open surface questions

Leave unresolved until that corpus exists:

- `project fn` versus property/subscript declaration syntax;
- whether one declaration can be syntactically access-polymorphic or has shared/mut clauses;
- exact `ref` / `ref mut` formation spelling;
- whether transparent direct projection/deref is ever admitted;
- public `Reborrow` protocol shape, if any;
- naming of target projection (`target`, `view`, language syntax).

The semantic place/projection model is strong enough to proceed without choosing these spellings now.
