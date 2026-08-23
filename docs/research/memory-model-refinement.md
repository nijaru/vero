# Memory model refinement — places, provenance, relocation, and validity

Status: **active vNext design direction**. This document refines and, where it
conflicts, supersedes the memory-model portions of `abstract-machine.md`,
`dependent-values.md`, and `vnext-design-baseline.md`.

Kero is still greenfield. The objective here is not compatibility with the
preview implementation; it is to avoid freezing the historical mistakes that
Rust, C/C++, Swift, and other systems languages are now spending years
repairing.

## Decision summary

Kero should use an object/place/access abstract machine with these properties:

1. every live storage object has a fresh semantic identity independent of its
   numeric address;
2. safe accesses are tracked as capabilities to **places** and their
   projections, not as user-written lifetime variables;
3. shared and exclusive accesses are flow-sensitive and end at last use;
4. dependent view values (`Ref`, `MutRef`, `Span`, `MutSpan`, and arbitrary
   user values containing them) carry structural dependency sets;
5. creating or deriving a raw pointer does not by itself freeze the source or
   invalidate safe access;
6. an actual conflicting access can invalidate a competing raw/unsafe access,
   and using an invalidated unsafe capability is undefined behavior;
7. raw pointers retain provenance through pointer-preserving derivation, while
   plain integer addresses do not automatically acquire dereference authority;
8. physical relocation is distinct from ownership transfer and is governed by
   a small `Relocatable` semantic capability;
9. result-place/in-place construction is a language semantic, not an optional
   copy-elision optimization;
10. safe typed values are always initialized and valid for their type;
11. raw byte exposure and construction use **asymmetric** verified capabilities
    rather than one overly broad “plain old data” marker;
12. Kero does not use C/C++ type-based aliasing as a general optimization rule;
13. ordinary dependent values remain normal structs/enums/generic arguments —
    there is no C#-style second-class “ref struct” universe;
14. invariant-bearing representation fields are explicitly auditable;
15. the model must have an executable KIR oracle and a small formal model before
    the language claims stability.

## Why a dedicated model is necessary

A systems language cannot safely delegate its memory semantics to LLVM.
Optimization needs to know when aliases can and cannot exist, while users need a
portable contract that survives different backends and future hardware.

Rust demonstrates the cost of leaving this area partly implicit. Its unsafe-code
aliasing model has evolved through Stacked Borrows and Tree Borrows, and an
August 2026 proposal, **Permissive Borrows**, is exploring a less lifetime-stack-
shaped model because raw pointers, custom references, allocator implementations,
self-referential async state, and ordinary unsafe data structures stress earlier
models. Rust is simultaneously formalizing borrow checking and expanding its
notion of user-defined projections.

Kero is early enough to define the source language around the abstraction we
actually want instead of preserving an implementation accident.

Relevant current Rust work:

- <https://internals.rust-lang.org/t/permissive-borrows/24542>
- <https://rust-lang.github.io/goals/2026/polonius.html>
- <https://rust-lang.github.io/goals/2026/roadmap-beyond-the-ampersand.html>
- Tree Borrows, PLDI 2025

The design also intentionally aligns with provenance-aware C work and
capability hardware such as CHERI: a machine address and authority to access an
object are not the same concept.

## 1. Storage objects and identities

A **storage object** is a live allocation or sub-allocation unit recognized by
the abstract machine. Examples include:

- a local or result place with materialized storage;
- an owning heap allocation;
- static storage;
- an arena/slab allocation;
- an externally supplied/foreign object admitted through an unsafe boundary;
- an MMIO or physical-memory object admitted by a platform capability.

Every storage object receives a fresh semantic identity for its lifetime.
Reusing the same numeric address after deallocation creates a **different**
storage identity.

This matters for use-after-free detection, optimizer reasoning, pointer
provenance, allocator reuse, and CHERI-like targets. Numeric address equality is
not sufficient to establish identity continuity.

Storage identity is normally compile-time/abstract-machine metadata. Conventional
hardware need not carry a hidden runtime object ID.

## 2. Places are the unit of access reasoning

A **place** identifies an object or a projection of an object:

```text
user
user.name
array[i]
packet.header.length
(*raw).field      # unsafe projection
```

The compiler represents place relationships explicitly:

```text
root storage
  └─ field / tuple / element / dereference projection
      └─ subprojection
```

A projection may be statically disjoint from another projection. Distinct struct
fields are disjoint. Array elements are disjoint when the compiler can prove the
indices differ. Dynamic cases use checked splitting/projection APIs rather than
wishful alias assumptions.

This place graph is shared by:

- borrow/access checking;
- dependent-value provenance;
- initialization state;
- partial destruction;
- unsafe obligation reporting;
- no-alias optimization facts;
- in-place construction;
- FFI/out-parameter validation.

The OOPSLA 2025 Place Capability Graph work for Rust is strong evidence that
place/capability reasoning scales to real systems code while remaining useful to
formal and static analysis.

## 3. Access capabilities

The semantic checker uses a deliberately small access vocabulary.

### Shared access

Shared access permits reads and further shared descendants. While a shared
access is live, ordinary mutation of overlapping non-interior-mutable storage is
forbidden.

### Exclusive access

Exclusive access permits reads, mutation, and creation of descendant shared or
exclusive accesses under reborrow/projection rules. Competing overlapping access
is excluded while the relevant descendant access is live.

The source-level common case remains:

```text
fn inspect(value: T)       # temporary shared access
fn update(mut value: T)    # temporary exclusive access
fn store(owned value: T)   # ownership transfer
```

The access capability is not a source lifetime parameter and does not need a
runtime tag.

### Capability descendants, not a global borrow stack

When an access is projected or reborrowed, the new access is a **descendant** of
the source capability. The compiler knows which ancestor storage it depends on
and what overlapping operations are blocked until last use.

This is a better conceptual base for Kero than requiring all unsafe references
to obey a single lexical stack discipline. It composes with user-defined views,
field projection, safe splitting, raw-pointer adapters, and self-referential
objects.

The precise invalidation rules still require formalization and executable tests.
Kero should borrow the useful insight from Permissive Borrows — invalidation is
driven by **conflicting use**, not merely by the existence of a raw pointer —
without claiming that an August 2026 research proposal is already a finished
language model.

## 4. Flow sensitivity and last use

Safe temporary accesses are nonlexical and flow-sensitive.

An access ends at its final use on a control-flow path unless a stored dependent
value, escaping closure, or structured child extends the dependency.

The compiler should spend complexity here so source does not need artificial
blocks or lifetime names merely to satisfy a conservative checker.

At control-flow joins the checker conservatively joins live access/dependency
facts. Diagnostics must identify:

1. the originating place/access;
2. the descendant/dependency path when relevant;
3. its final live use on the failing path;
4. the conflicting operation;
5. a concrete repair when one exists.

## 5. Dependent values are ordinary values

`Ref[T]`, `MutRef[T]`, `Span[T]`, and `MutSpan[T]` are ordinary value types whose
validity depends on storage owned elsewhere.

Every checked value has an internal dependency set:

```text
Deps(value) = { zero or more storage/place anchors }
```

Dependencies propagate structurally through arbitrary tuples, structs, enums,
optionals, results, closures, and generic containers. An owning wrapper does not
magically erase a nested dependency.

This avoids the historical C# `ref struct` problem. `Span<T>` was initially a
special stack-only category with severe restrictions around generics,
interfaces, async, iterators, arrays, and storage; C# 13 has had to relax many of
those restrictions through `allows ref struct` and additional special rules.
Kero should model the actual **edge relationship** instead of making “contains a
borrow” a second-class type universe.

Relevant C# experience:

- <https://learn.microsoft.com/en-us/dotnet/csharp/language-reference/builtin-types/ref-struct>
- <https://learn.microsoft.com/en-us/dotnet/csharp/language-reference/proposals/csharp-13.0/ref-struct-interfaces>

## 6. `Ref[T]` is semantic, not necessarily pointer-shaped

A Kero `Ref[T]` is semantically a shared reference to a place. `MutRef[T]` is an
exclusive reference capability to a place.

The language does **not** promise that either is represented as a raw machine
pointer. For a small value whose address identity is unobservable, an ABI may
copy bits/register state while preserving reference semantics. If source takes a
raw/stable address or otherwise observes place identity, the compiler must
materialize and preserve an addressable place.

Swift 6.4's `Ref`/`MutableRef` design independently arrived at the same useful
separation: the reference semantics are the contract, while a small value may be
passed by value as an implementation detail.

Relevant Swift work:

- <https://github.com/swiftlang/swift-evolution/blob/main/proposals/0519-ref-mutableref-types.md>

This gives Kero freedom to use the best calling convention without turning an
optimization into a semantic copy.

## 7. Binding mutability is not reference capability mutability

`let` and `var` describe whether the **binding's stored value can be replaced**.
They do not strip capabilities contained inside that value.

Therefore this should be valid:

```text
let r: MutRef[State] = get_state_ref(...)
r.value.count += 1
```

The binding `r` is not reassigned. The exclusive capability it owns is used to
mutate its target.

This avoids a problem identified by Swift's current `MutableRef`: Swift may
require mutable access to the reference wrapper merely to exercise its exclusive
access, motivating proposals for a new ownership mode or reborrowing machinery.
Kero's place-capability graph should model this directly rather than adding a
fourth everyday parameter/access mode.

A descendant mutable projection temporarily reserves/reborrows the exclusive
capability; after the descendant's final use, the parent capability is usable
again.

## 8. User-defined projections

Built-in fields and standard views must not form a privileged island.

Kero should support one restricted zero-cost **projection** abstraction that
maps an access to one or more descendant places while preserving dependency and
exclusivity facts.

The exact syntax remains experimental. A conceptual declaration is:

```text
project MatrixView.row(self, index: Int) -> Span[T]:
    ... checked/unsafe projection proof ...
```

Desired semantics:

- shared access to the receiver yields shared descendants;
- exclusive access may yield exclusive descendants when the declaration proves
  the relationship;
- dependencies are compiler-known and preserved;
- direct projection performs no allocation or hidden callback/coroutine;
- arbitrary user code cannot simply assert disjointness in safe source;
- unsafe projection implementations state explicit bounds/provenance/disjointness
  obligations.

Do **not** copy a large accessor vocabulary (`get`, `set`, `borrow`, `mutate`,
`yield borrow`, `yield mutate`, etc.) unless workloads prove distinct semantics
are required. Access that needs setup/teardown (locks, mapped windows, temporary
decoding) is better expressed as an ordinary scoped callback/guard rather than a
general hidden-yield accessor model.

## 9. Raw pointer provenance

A raw pointer contains two abstract components:

```text
RawPtr = numeric address + provenance/authority
```

The physical representation on ordinary hardware may be only the address. The
second component constrains legal operations in the abstract machine.

### Pointer-preserving derivation

Operations such as field projection, bounded pointer arithmetic, casts that
preserve storage identity, and reborrowing retain provenance derived from the
source pointer/object.

### Integer addresses

An `Addr`/integer is a numeric address, not dereference authority.

Converting a pointer to an address may expose its numeric location, but an
arbitrary integer with the same bits does not automatically recover provenance.

Kero should avoid a global “find any exposed allocation whose address matches”
semantic if possible. Reconstructing an ordinary dereferenceable pointer from an
integer should require either:

- an explicit provenance donor/token tied to the source storage; or
- a narrow platform/foreign capability whose job is to establish external
  storage (MMIO, physical memory, firmware tables, foreign allocators, etc.).

The exact API will be validated against C interoperability and real kernel/MMIO
workloads before stabilization.

### Creating raw pointers is not itself a conflict

Obtaining a raw pointer from a safe place does not, by itself, freeze the whole
object for the raw pointer's arbitrary lexical lifetime. Systems libraries need
to derive and store raw addresses while continuing to operate on the owning
object.

Instead, the unsafe code that later **uses** the raw pointer must still possess a
valid capability/provenance path compatible with intervening conflicting access.
A conflicting safe/exclusive operation may invalidate a raw capability; using
it afterward is UB.

This is intentionally more permissive than treating raw-pointer creation as a
long-lived borrow while still giving the optimizer a clear conflict model.

## 10. Interior mutability

Shared access normally freezes overlapping ordinary storage against mutation.

Safe interior mutability exists only through compiler-known/audited primitives:

- single-threaded cell-like storage;
- atomics;
- locks/synchronization primitives;
- specialized runtime cells with explicit contracts.

The place graph records which field/subobject has interior-mutable semantics;
it does not conservatively erase alias facts for an entire aggregate.

An ordinary cell that permits unsynchronized shared mutation is not `Sync`.
Atomics and synchronization types establish their own concurrency rules.

## 11. No general C/C++ type-based alias rule

Kero should not say that two pointers cannot alias merely because their static
pointee types differ.

Optimization facts come from:

- ownership and exclusive access;
- place/projection disjointness;
- provenance/storage identity;
- explicit layout/representation contracts;
- validated noalias facts from FFI adapters.

Typed loads/stores additionally require correct alignment, initialized storage,
and a valid representation of `T`.

This makes type-punning errors explicit without importing C's difficult
strict-aliasing folklore into the normal language.

## 12. Ownership transfer versus physical relocation

An **ownership transfer** changes who is responsible for an affine value.
A **relocation** changes the physical address of an already-materialized object.
These are different semantic operations.

Kero's working `Relocatable` capability means:

> an existing materialized object of this type may be transferred to a different
> physical storage location while preserving its abstract value, dependencies,
> and provenance obligations.

Most ordinary values derive `Relocatable` structurally. A type with internal
self-pointers, an intrusive link registered by address, DMA/OS registration, or
another address-identity invariant may be non-relocatable.

Rust's 2026–27 `Move` work is strong evidence for making this a type property
rather than reproducing `Pin[T]`:

- <https://rust-lang.github.io/rust-project-goals/2026/move-trait.html>

### No implicit user-defined move constructor

Do not initially add C++-style user-defined move constructors/destructive moves
as an implicit language hook. They make generic reasoning and exception/failure
semantics much harder.

If an object is relocatable, relocation preserves its abstract value. The
compiler may use registers, typed field moves, or representation copies as legal
for the type. If it is not relocatable, the object stays at its established
address.

## 13. Result places and mandatory in-place construction

Kero expressions conceptually **initialize a destination place**.

For an expression producing `T`, the compiler may know the final result place
before evaluating the expression. For non-relocatable values this is not merely
an optimization: the program must construct directly into its final storage.

Examples:

```text
let x = Immobile.new(...)
```

`Immobile.new` initializes `x`'s result place directly.

```text
let outer = Outer {
    inner: Immobile.new(...),
}
```

The inner constructor initializes `outer.inner` directly.

Returning a non-relocatable value similarly uses caller-provided/result-place
construction rather than constructing a temporary and moving it.

### Moving an already-materialized non-relocatable object

This source is not automatically valid:

```text
let x = Immobile.new(...)
let y = Wrapper { inner: consume(x) }
```

If `Wrapper.inner` is a distinct physical place, this would relocate `x` and is
rejected. It is legal only when the language/optimizer can *semantically* reuse
the same place under a defined place-forwarding rule, not as a fragile optional
optimization.

Containers that physically move elements during growth/compaction require
`T: Relocatable`. Containers designed for immobile values use stable nodes,
slabs, segmented storage, or caller-provided placement; Kero does not silently
box `T` merely to satisfy a container API.

Rust's current in-place-initialization work exists for the same class of Linux
kernel, C++ interoperability, large-value, and immobile-type problems. Kero
should make the destination-place model foundational rather than retrofit it.

## 14. Initialization and partial initialization

Storage and a valid `T` are distinct abstract-machine states.

Ordinary safe bindings never expose uninitialized `T` values. Low-level code
uses an explicit `Uninit[T]` / `MaybeUninit[T]`-like storage abstraction.

The compiler tracks initialized subplaces so fallible aggregate construction can
clean up exactly the fields that became initialized before failure.

Safe helper APIs should support:

- initialize one field/place exactly once;
- construct an aggregate in a caller-provided place;
- expose an FFI out-pointer without pretending a `T` already exists;
- transition `Uninit[T] -> T` only after compiler proof or an audited unsafe
  assertion of full valid initialization.

`Uninit[T]` does not run `T`'s destructor.

## 15. Partial moves and destructor boundaries

A custom destructor receives a destructing mutable place. It may mutate or
consume individual fields but may not consume, move, or resurrect `self` as a
whole. Any fields still initialized when the destructor completes are destroyed
automatically in the specified reverse field order.

Swift's August 2026 SE-0544 independently converges on this rule because allowing
a destructor to consume or mutate whole `self` creates resurrection/recursive-
destruction hazards:

- <https://github.com/swiftlang/swift-evolution/blob/main/proposals/0544-mutate-or-consume-in-deinit.md>

Outside the defining abstraction, arbitrary partial moves out of a type with a
custom destructor or invariant-bearing representation are rejected unless the
type explicitly exposes a consuming projection/operation. Otherwise callers
could leave a representation state the destructor was never written to handle.

Pattern guards likewise must not irreversibly consume fields before the guard
succeeds. Destructive matching uses a two-phase rule: test/guard first, then
commit moves.

## 16. Guaranteed normal destruction without a `Forget` capability

Kero does **not** need to copy Rust's historical `Forget` capability hierarchy.
Rust needs it because `mem::forget` is already universally safe and backwards
compatibility prevents simply removing that assumption.

Greenfield Kero can adopt the simpler rule:

> A live owned value in safe code is either transferred or deterministically
> destroyed on every normal lifetime end.

There is no universally safe “forget this without cleanup” operation.

Therefore the initial operational capability set can drop the provisional
`Discard`/`Forget` axis. `@must_use`/must-handle values address ignored return
values, while deterministic destruction handles ordinary owned resources.

A future **selectively linear** capability that requires a specific terminal
operation rather than ordinary destruction is evidence-gated. Structured async
scopes should solve scoped task joining without forcing every user resource into
exact linear typing.

Abandoning storage to process-lifetime/foreign ownership is an explicit unsafe or
runtime transfer boundary.

## 17. Value validity and raw bytes

A live typed value is always valid for its type.

Invalid boolean values, invalid enum discriminants, malformed references,
uninitialized typed fields, and other invalid `T` representations cannot be
observed as ordinary safe `T` values.

Padding is not ordinary semantic data and may be uninitialized unless an
explicit representation contract normalizes it.

### Do not use one `PlainData` bit

The earlier `PlainData` research idea is too coarse. Reading a value's bytes and
constructing a value from arbitrary bytes are different safety promises.

Swift's 2026 safe-byte-conversion work makes the same distinction. Kero should
investigate compiler-verified capabilities with working names such as:

```text
ByteReadable       # exposing the initialized representation as bytes is safe
ByteConstructible  # every permitted input bit pattern yields a valid independent T
Zeroable           # all-zero representation is a valid T
```

Exact names are open.

`ByteReadable` requires that exposed bytes are deterministic/initialized under
its contract; no hidden uninitialized padding or secret/provenance metadata may
leak.

`ByteConstructible` is stronger/different: raw initialized bytes of the declared
size/alignment can safely become a `T`. Pointer/ownership/provenance-bearing
values do not satisfy this merely because their machine representation is a
word.

`Zeroable` remains separate because zero-validity does not imply all bit
patterns are valid.

Unsafe manual conformance is an audited representation promise and should be
owned by the type's defining module/package.

### Native representation is not serialization

These capabilities concern an explicitly declared native-memory representation.
They do not define a stable wire/file format. Cross-version/protocol
serialization uses explicit encoding types/APIs.

### Typed relocation is not byte serialization

A compiler may lower legal relocation of a pointer-containing value to a machine
`memcpy` when the target representation permits it. Semantically that is a
**typed relocation** that preserves abstract provenance; it does not mean users
can round-trip the value through arbitrary bytes and recreate pointer authority.

## 18. Unsafe invariant-bearing fields

Kero should retain the greenfield decision to mark representation fields whose
mutation can violate a safety invariant relied on by unsafe code.

A vector-like type may have `data`, `len`, and/or `cap` in one invariant group.
Mutation/replacement of those fields requires an unsafe proof context even inside
otherwise safe methods.

Rust is only now stabilizing unsafe fields after years in which auditing a safe
wrapper required finding **all safe code that could mutate invariant-critical
fields**:

- <https://rust-lang.github.io/goals/2026/unsafe-fields.html>

Kero should make the audit boundary machine-readable from the beginning.

The implementation should support invariant groups rather than forcing each
field to appear logically independent when several fields jointly encode one
representation property.

## 19. Memory-order and concurrency boundary

The aliasing model and the concurrency memory model meet at shared mutation.

Safe ordinary conflicting non-atomic access across concurrent execution is
unrepresentable without violating `Send`/`Sync`, access, or unsafe contracts.
Atomics and synchronization introduce happens-before/order semantics explicitly.

Volatile access is a separate hardware-observability operation and never creates
thread synchronization by itself.

The detailed atomic model remains in the concurrency design but must share the
same object/provenance identities defined here.

## 20. Optimizer contract

The optimizer may exploit facts proven by the Kero checker/KIR:

- exclusive access/noalias for the proven interval;
- place disjointness;
- object/provenance identity;
- initialized/valid-value facts;
- non-relocation/address stability;
- dependency lifetime;
- explicit relaxed numeric/atomic contracts.

It may not invent stronger assumptions from:

- static pointee type alone;
- mere creation of a raw pointer;
- optimization/build mode;
- a foreign call without an adapter contract;
- undocumented allocator/address behavior.

Safety checks may disappear only when a proof preserves the same source
semantics.

## 21. KIR representation

Before verification/lowering, KIR or its semantic predecessor needs explicit
facts for:

- storage/object IDs;
- places and projection paths;
- initialization states;
- ownership transfers;
- physical relocations/place forwarding;
- shared/exclusive access capabilities and descendants;
- dependency sets;
- raw pointer provenance derivation;
- unsafe assumptions/obligation IDs;
- interior-mutability regions;
- destruction/partial destruction.

Backend IR does not need to retain all of these as runtime data. Verification
turns them into concrete optimization legality facts and diagnostics.

## 22. Executable and formal validation

Do not stabilize this model from prose alone.

Build a small reference semantics covering at least:

1. shared/exclusive reborrowing and last use;
2. nested field projection;
3. dynamic checked splitting;
4. stored multi-source dependent values;
5. raw pointer derived then safe mutation then unsafe reuse;
6. raw sibling pointers with disjoint places;
7. allocator free/reuse at the same numeric address;
8. integer address round trips with and without provenance donor;
9. interior mutability;
10. non-relocatable result-place construction;
11. container rejection of non-relocatable elements when growth moves them;
12. partial aggregate initialization and error cleanup;
13. destructor field consumption;
14. byte-read/byte-construct capability checks;
15. FFI pointer provenance establishment;
16. MMIO/physical-address construction;
17. differential execution against native LLVM/MLIR lowering.

Fuzz the KIR/interpreter and compare alternative optimization levels. A formal
model should encode the same place/capability transitions; it must not be a
separate simplified language with subtly different rules.

## 23. Decisions intentionally still open

The semantic direction above is stronger than any particular spelling. Keep
these open until prototypes exist:

- exact name of `Relocatable`;
- exact `Ref`/`MutRef` projection surface;
- whether explicit ambiguous dependency contracts use `from`, another clause,
  or API metadata syntax;
- syntax for constructing into an explicit user-provided place;
- exact integer-address/provenance-donor API;
- whether invariant groups receive dedicated source syntax;
- final names/requirements for safe byte capabilities.

These are surface choices. The important work is to prove the abstract machine
first.

## Updated design consequences

This refinement changes the vNext baseline in four material ways:

1. remove provisional `Discard`/`Forget` as a core capability; deterministic
   normal destruction is the language default and safe universal forgetting
   simply does not exist;
2. make `let`/`var` binding replacement independent from exercising a stored
   exclusive reference capability;
3. define `Ref[T]` semantically as a reference to a place, not as a guaranteed
   pointer-shaped ABI value;
4. split the provisional `PlainData` idea into asymmetric byte-reading,
   byte-construction, and zero-validity contracts.

These should be treated as the current design direction in future normative
rewrites.