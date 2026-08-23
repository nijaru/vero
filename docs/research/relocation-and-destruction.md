# Relocation and destruction capability model

Status: **active vNext design direction**. This document promotes the semantic `Relocatable` distinction from provisional research into the current architecture while leaving opt-out spelling open.

Kero must distinguish ownership transfer from physically changing an object's memory location. It must also guarantee deterministic normal destruction without recreating Rust's historical safe-`forget` constraint.

## Decision summary

1. `Relocatable` is a real compiler-known semantic capability: a live value of `T: Relocatable` may have its physical storage address changed while preserving its abstract meaning.
2. Plain generic `T` does **not** implicitly mean `T: Relocatable`. Operations require the capability only when they may actually relocate an existing live value.
3. Ordinary concrete value types are compiler-derived relocatable unless they contain/declare a non-relocatable component or explicitly opt out for an invariant the compiler cannot infer.
4. A type may explicitly opt out of relocation to support self-reference, intrusive linkage, registered/DMA addresses, foreign callbacks storing addresses, or other stable-address invariants. Exact declaration spelling remains open.
5. Ownership transfer (`owned`, `consume`, return, aggregate construction) does not intrinsically require `Relocatable`; result-place/address-passing lowering can transfer ownership without moving bytes/address.
6. Result-place/in-place construction is required to create non-relocatable values directly in final storage.
7. `Relocatable` says only that relocation is semantically permitted; it does **not** mean relocation can be implemented by `memcpy`/bit-copy.
8. The compiler tracks a stronger internal `TriviallyRelocatable`/bitwise-relocation fact for optimization and low-level relocation primitives. User code does not initially implement this property as an ordinary unsafe protocol.
9. A standard compiler-known `relocate` operation can move a `Relocatable` value from initialized source storage into uninitialized destination storage while ending the source lifetime exactly once; implementation may call move logic or optimize to bulk byte relocation when proven valid.
10. Contiguous containers may support non-relocatable elements when operations do not move existing elements; operations that can reallocate/compact/swap elements require `Relocatable` or use a stable-storage container strategy.
11. Moving an owning **handle** (`Box[T]`, region handle, pointer owner) does not relocate its pointee; `Box[!Relocatable]` can therefore be relocatable as a handle when its own fields permit it.
12. Kero provides no safe universal `forget`/leak operation that discards a live owned value without normal destruction.
13. On every normal safe lifetime end, initialized owned values are deterministically destroyed exactly once unless ownership has transferred.
14. Terminal traps/abort/process termination remain outside the normal-destruction guarantee and do not unwind.
15. Kero does not initially add a general “must be explicitly consumed; implicit Drop forbidden” linear capability. `must_use`-style API diagnostics and structured scope rules cover current workloads; a stronger linear-finalization capability requires new evidence.
16. Destruction and relocation are independent: a non-relocatable self-referential value can still have a normal deterministic destructor.
17. Custom destructor/partial-destruction rules remain those in `patterns-and-destruction.md`.

## Why promote `Relocatable`

Stable-address requirements are not rare implementation accidents. They appear in:

- self-referential structures;
- async/runtime frames;
- intrusive kernel lists/trees;
- DMA/registered I/O buffers;
- foreign APIs that retain object addresses;
- synchronization primitives with OS/runtime registration;
- memory-mapped/device descriptors;
- data structures storing interior pointers.

Rust historically treated every value as movable and encoded stable placement through `Pin`, which then appears in pointer/receiver APIs. Rust's accepted 2026 `Move` project explicitly aims to replace this with a type capability and eventually deprecate `Pin` as the fundamental model.

Kero has no compatibility reason to adopt the wrapper first.

## 1. Ownership transfer versus relocation

Consider:

```text
fn make() -> Immobile:
    Immobile.new(...)

let x = make()
```

Source semantics transfer ownership of the produced value into `x`.

They do **not** require the implementation to:

1. create a complete `Immobile` temporary at address A;
2. copy/move it to address B;
3. destroy A.

Instead the caller provides `x`'s result place and `make` initializes directly there.

Therefore returning/passing an owned non-relocatable type is not inherently illegal.

The compiler/KIR distinguishes ownership edges from physical storage relocation operations.

## 2. What actually requires relocation

Operations that may require existing live address change include:

- growing a contiguous vector/list by moving elements to a new allocation;
- compacting a buffer;
- swapping two live values by moving their storage identities;
- moving an initialized stack/local object into another independent storage place when result-place forwarding cannot apply;
- some enum/aggregate representation transformations;
- explicit relocation primitives.

These operations require `Relocatable` for the affected live type or use a different algorithm/storage representation.

Compiler optimization can eliminate/source-forward many apparent moves before enforcing a physical relocation, but the source API cannot depend on an optimizer happening to eliminate an operation that would otherwise be illegal.

## 3. Generic bounds are operation-driven

Do not declare:

```text
fn identity[T: Relocatable](owned x: T) -> T
```

merely because ownership flows through the function.

This should work for any appropriate value:

```text
fn identity[T](owned x: T) -> T:
    x
```

KIR/result-place lowering forwards the owner/result place.

By contrast:

```text
fn swap_in_place[T: Relocatable](mut a: T, mut b: T):
    ...
```

can legitimately require relocation if its semantics exchange the two complete objects while preserving place identities.

A stable-address-aware API may instead swap handles/content fields without relocating the underlying objects.

## 4. No implicit generic `Relocatable`

This is critical for evolution.

Rust's 2026 trait-evolution project explicitly calls out the difficulty of adding implicit `Move`/sized capabilities: if a generic parameter silently gets such a bound, later removing it to support immobile types becomes a breaking API change.

Kero already chose capability-neutral generics. Therefore:

```text
fn f[T](...)
```

does not promise `T: Relocatable`.

The body may only use operations available without that capability.

If it needs one, the public signature says so and compatibility tooling records the requirement.

## 5. Structural derivation

For ordinary nominal types, relocatability is compiler-derived structurally when safe.

Examples:

- integers/floats: relocatable;
- `String` owner handle: normally relocatable if its representation stores external allocation pointers rather than self-pointers;
- `Box[T]` handle: relocatable independent of pointee `T` if moving the box does not move the allocation;
- struct of relocatable fields with no address-sensitive invariant: relocatable;
- struct containing a non-relocatable inline field: non-relocatable;
- fixed array `[T; N]`: relocatable iff `T` is relocatable;
- `Optional[T]` / `Result[T,E]`: relocatable iff relevant inline payloads are relocatable under their representation contract;
- closure environment: derived from captures plus compiler-generated frame/address invariants.

A user-defined custom destructor does not automatically imply non-relocatable.

## 6. Explicit opt-out

Some invariants are semantic but not structurally inferable:

```text
struct Node:
    next: RawPtr[Node]
    prev: RawPtr[Node]
```

The type author may intend an initialized `Node` to be intrusive/self-linked and therefore require stable address.

The language needs an explicit opt-out declaration, conceptually one of:

```text
@immobile
struct Node: ...
```

or

```text
struct Node: !Relocatable
```

Exact spelling remains open.

Opting out is a safe restriction: it removes operations. It does not require `unsafe` merely to say “do not move this value.”

Unsafe code inside the type may rely on that compiler-enforced guarantee.

## 7. State-dependent stability should use types/states, not hidden bits

Avoid a model where an ordinary value of one nominal type is relocatable until some method silently flips an internal “pinned” runtime state after which the compiler must somehow know not to move it.

If a lifecycle genuinely transitions from movable construction/configuration into address-stable active state, prefer an explicit type-state/owned transformation:

```text
Builder -> ActiveImmobile
```

or construct the final non-relocatable type directly in its result place.

This keeps relocatability statically knowable.

Library internals can use `Uninit` during construction without exposing a movable fully initialized final type.

## 8. Result-place construction

Every constructor/return path for a non-relocatable value must be compatible with final-place initialization.

This includes fallible construction:

```text
fn init(...) -> Result[Immobile, Error]
```

The successful `Immobile` payload is initialized directly in the caller/result variant's final storage when required; failure initializes only the error path and correctly cleans partially initialized fields.

This is why result-place semantics must be in KIR before immobile types stabilize.

## 9. Boxed/stable storage

A heap/stable-storage owner can contain non-relocatable values:

```text
Box[Immobile]
```

Construction initializes the pointee directly in allocated storage.

The box **handle** can move if its own representation is relocatable because the pointee stays at the same address.

The same applies to stable arena slots, slab handles, intrusive container owners, and device allocations.

Kero should make this distinction visible in diagnostics: “moving the owner handle is allowed; relocating the pointee is not.”

## 10. Contiguous collections

A `List[T]` design should not necessarily impose `T: Relocatable` on the **type declaration**.

Possible useful behavior:

- construct a list with fixed/reserved capacity and insert non-relocatable elements directly into unused slots;
- access/remove final elements where no other live element relocation is needed;
- reject/disable `reserve`, growth, middle insert/erase/compaction operations that require moving elements unless `T: Relocatable`;
- offer stable-slot/deque/node/arena collections for freely growable non-relocatable values.

Whether this method-level capability split is ergonomic enough must be benchmarked, but it follows capability-neutral generics cleanly.

Do not globally outlaw `List[Immobile]` before workloads establish what operations are needed.

## 11. Explicit relocate operation

Low-level collection/runtime implementations need a compiler-understood lifetime operation conceptually:

```text
relocate(source, destination_uninit)
```

with `T: Relocatable`.

Semantics:

1. destination is valid uninitialized storage for `T`;
2. the abstract value/ownership transfers to destination;
3. source lifetime ends;
4. source is not separately destroyed afterward;
5. destination becomes initialized exactly once;
6. dependencies/provenance are adjusted according to relocation semantics;
7. operation cannot be duplicated or treated as copy.

This is distinct from `copy`, `clone`, and raw `memcpy`.

## 12. Trivial/bitwise relocation is stronger

Some relocatable types can be relocated merely by moving their object representation bytes and ending the source lifetime.

Others require semantic relocation code because internal representation must be adjusted.

C++'s trivial-relocation proposals demonstrate both the optimization value and the difficulty of letting user/library traits accidentally promise byte-relocation validity.

Kero initial direction:

- compiler derives an internal `TriviallyRelocatable` fact from representation/ownership/provenance knowledge;
- the optimizer/runtime relocation primitive uses it automatically;
- compile-time tooling may query it for diagnostics/codegen inspection where useful;
- ordinary users do not initially write an unsafe conformance to claim it;
- FFI/provider internals can use a narrowly audited compiler intrinsic if required.

Only expose it as a public unsafe capability if real custom-layout types cannot achieve needed performance without doing so.

## 13. Byte-readable/copyable is not relocatable

Keep these concepts separate:

- reading stable bytes from a value;
- constructing a valid value from arbitrary bytes;
- copying/duplicating a value;
- relocating the unique live value by moving representation.

A pointer-owning object might be trivially relocatable while arbitrary byte deserialization into it is unsafe/invalid.

A `Copy` numeric is both copyable and trivially relocatable, but that coincidence should not define the concepts.

## 14. Replacement/assignment

Replacing a value **in the same place** need not relocate the old object:

```text
x = make_new()
```

semantics can be:

1. evaluate/prepare new result according to overlap rules;
2. destroy old `x`;
3. initialize the same `x` place directly with new value.

Therefore assignment to a `var` containing a non-relocatable type can be legal when no dependent access/invariant forbids replacement and the new value is constructed in place.

An API whose stable identity must persist across replacement can simply not expose whole-value replacement (e.g. owning binding/access restrictions/type API).

## 15. Swap

A generic whole-value `swap(a,b)` changes which abstract values occupy two physical addresses and therefore relocates both existing values.

It requires `T: Relocatable` unless a type provides another semantically distinct operation such as swapping internal movable handles/content while keeping each immobile object's identity/address fixed.

Do not special-case `swap` as universally safe.

## 16. Destruction guarantee

Kero's default safe lifetime rule is stronger than historical Rust:

> every initialized owned value that reaches a normal safe end of lifetime is destroyed exactly once unless ownership was transferred.

Safe source has no universal operation that simply erases this obligation.

This enables libraries to rely on normal cleanup for:

- lock guards;
- transaction rollback guards;
- scoped resource registrations;
- foreign handle release;
- temporary file cleanup;
- region/shared-owner release.

Terminal abort/trap does not contradict this because it ends normal execution without unwinding.

## 17. No `Forget` capability needed

Rust needs a `Forget` capability because compatibility requires `mem::forget` to remain safe for historical types and new types need a way to opt out.

Kero starts without safe universal forget.

Therefore the simpler model is:

- normal safe values carry deterministic cleanup obligation by default;
- transferring to another safe owner transfers that obligation;
- intentionally handing lifetime/destruction to foreign/immortal/raw storage crosses an explicit unsafe/provider boundary;
- process termination/trap may skip cleanup by definition.

Do not add `Forget` merely to mirror Rust's repair mechanism.

## 18. No general `Destruct`/linear capability yet

There is a separate possible feature: types that **cannot** be implicitly destroyed and require callers to perform one explicit protocol action.

Examples sometimes proposed include mandatory transaction commit, must-send builders, session protocols, or async child handles.

Current Kero mechanisms cover known cases better:

- transaction `Drop` can rollback while explicit `commit` changes state;
- must-use values prevent ignored result expressions;
- structured async scope/compiler epilogues ensure children are joined without async `Drop`;
- type-state APIs encode required protocol sequencing where needed.

A universal “not implicitly destructible” capability would significantly change control-flow checking and generic/container usability.

Leave it out until a corpus demonstrates safety/correctness problems that cannot be cleanly solved by these mechanisms.

## 19. Destructors of non-relocatable types

A non-relocatable value can have an ordinary deterministic destructor.

Once destruction begins, its address remains stable through completion.

The destructor can therefore rely on self-references/intrusive links remaining location-correct while it unlinks/releases them.

The checker must not move the object as part of drop elaboration.

This is one of the advantages of a type-level relocation contract over `Pin` wrappers around arbitrary places.

## 20. Partial destruction

Follow `patterns-and-destruction.md`:

- structurally dropped types may support caller partial moves/destruction where remaining fields can be independently cleaned;
- a type with custom whole-value destructor cannot be externally partially moved;
- inside its destructor, the type can consume fields and remaining initialized fields auto-destroy.

Non-relocatability does not change these rules except that field operations cannot relocate the containing immobile object.

## 21. Async/structured concurrency

Direct async frames that need stable address can be compiler-generated non-relocatable values.

No public `Pin` type is required.

Structured child handles/scopes rely on Kero's normal destruction/lexical async epilogue guarantee rather than a safe-forget loophole.

If a child frame itself moves to a worker/runtime-owned allocation before becoming address-stable, that lifecycle transition occurs before self-referential/non-relocatable state is initialized or through result-place construction in final runtime storage.

## 22. FFI/DMA registration

An object passed to a foreign API that retains its address must become/stay in a storage representation whose relocation contract guarantees stability.

Preferred APIs:

- construct the registered object directly in a non-relocatable owner/type;
- allocate stable storage first, then register pointer;
- return an owned registration guard that ties foreign retention to object lifetime.

Do not dynamically toggle a hidden “pinned” bit on an otherwise freely relocatable value.

DMA/device buffers similarly use stable owner types/storage domains.

## 23. KIR representation

KIR tracks for every relevant type/place:

- relocatable capability;
- address-stable/non-relocatable storage requirement;
- result-place construction;
- explicit relocation operations;
- source/destination initialization state;
- bitwise-relocation eligibility as compiler fact;
- ownership transfer separate from relocation;
- destruction obligation and completion.

Backend lowering may eliminate relocation operations, but cannot introduce a physical relocation of a non-relocatable live object.

## 24. Diagnostics

Examples:

- “`Node` requires a stable address; this list growth would relocate existing elements. Reserve final storage before initialization or use a stable-slot collection.”
- “returning `Node` does not require relocation; it can be constructed in the caller's result place.”
- “`swap` requires `T: Relocatable`; `DeviceRegistration` opts out of relocation.”
- “raw byte copy cannot relocate this type; use the compiler relocation operation.”
- “this generic body physically relocates `T`; add an explicit `T: Relocatable` requirement.”

Machine-readable diagnostics distinguish ownership moves from physical relocation.

## Open surface questions

Only the following remain open:

1. exact opt-out syntax (`@immobile`, `!Relocatable`, etc.);
2. exact public spelling/name if `Relocatable` corpus testing finds a clearer concise term;
3. relocation intrinsic/library API surface for custom containers;
4. extent to which `List[!Relocatable]` operations are useful versus steering users to stable containers;
5. whether compiler bitwise-relocation facts ever need a public unsafe protocol;
6. explicit type-state library conventions for movable-builder -> immobile-active transitions.

The semantic capability itself is no longer considered optional.

## Acceptance tests

Require:

1. return non-relocatable value through result place with no move;
2. `Box[Immobile]` handle moves while pointee address remains stable;
3. intrusive list node destructor relying on stable address;
4. DMA/foreign registered object cannot be accidentally relocated;
5. generic identity works without `Relocatable` bound;
6. generic swap rejected without `Relocatable`;
7. contiguous collection growth requiring `Relocatable`;
8. stable-slot collection supporting non-relocatable types;
9. compiler optimization of trivial relocation to `memmove`/register copies;
10. nontrivial relocatable type running semantic relocation correctly;
11. attempt to raw-memcpy-relocate representation rejected/unsafe where not valid;
12. async self-referential frame with no public `Pin`;
13. custom destructor on immobile object with stable address through drop;
14. no safe operation equivalent to forgetting/leaking destructor obligation;
15. normal error/None/cancellation paths destroy owned resources exactly once.
