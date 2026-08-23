# Kero abstract machine — design draft

Status: research/normative-candidate. This document defines the semantic vocabulary Kero should converge on before low-level, FFI, freestanding, concurrency, or optimizer contracts stabilize.

## Goals

The abstract machine exists to answer questions that cannot safely be delegated to LLVM, MLIR, C, Mojo, or a particular runtime:

- what owns storage;
- when a value is initialized;
- when a move invalidates a source;
- what a shared or exclusive access means;
- what a dependent view depends on;
- when two places are disjoint;
- what provenance a raw pointer carries;
- what happens when a pointer address is exposed as an integer;
- what volatile means;
- what atomics mean;
- when cleanup is guaranteed;
- what a trap does;
- what an optimizer is allowed to assume.

The model should be precise enough to justify safety and optimization, but small enough that programmers rarely need its vocabulary directly.

## 1. Program state

At a conceptual level, execution consists of:

```text
ProgramState = {
    storage objects,
    binding state,
    initialization state,
    ownership state,
    active accesses,
    dependent values,
    raw pointers,
    execution stack,
    cleanup stack,
    target/provider state,
}
```

This is a semantic model, not a required implementation data structure.

## 2. Storage objects

A **storage object** is a live region of storage with an identity.

Conceptual properties:

```text
StorageObject {
    identity
    extent
    alignment
    address_space
    lifetime_state
    initialization_map
    ownership_root
}
```

Examples:

- a local variable whose address is materialized;
- an allocation owned by `Box[T]`;
- `List[T]` backing storage;
- static storage;
- a foreign allocation wrapped by Kero;
- an arena region;
- device/global/shared memory;
- MMIO storage represented through an unsafe provider boundary.

An implementation may scalarize, stack-promote, eliminate, or merge physical representations only when observable Kero semantics remain identical.

A storage identity is a semantic notion used for provenance/access reasoning. It need not exist at runtime.

## 3. Values and bindings

A **value** is the result of evaluating an expression.

A **binding** names a value or storage place according to source semantics.

Bindings have:

- mutability (`let` or `var`);
- initialization state;
- ownership/use state for affine values;
- source lifetime/scope.

`let` prevents assignment through that binding's ordinary place. `var` permits assignment when access rules allow it. Neither changes whether a type is `Copy`, affine, shared, dependent, or allocated.

## 4. Places

A **place** denotes a storage location or subobject that can participate in access, initialization, assignment, copy, or move operations.

Examples:

```text
x
x.field
a[i]
box.value
```

A place has a root storage identity plus a projection path.

Conceptually:

```text
Place = Root + Projection*
```

Projection kinds can include:

- struct/tuple field;
- enum payload after variant proof;
- constant index;
- runtime checked index;
- range/subspan;
- dereference/project through a checked view;
- user-defined restricted projection when that feature is stabilized.

The compiler may use more precise representations for disjointness and interior invalidation.

## 5. Ownership

Every affine owned value has one logical owner at a time.

A move transfers ownership and makes the source unavailable as a value until reinitialized when reinitialization is legal.

A move does not imply a physical byte copy. Backends should normally lower moves through SSA/value transfer, destination passing, or storage reuse.

For `Copy` types, an ordinary value use may duplicate the value instead of moving it. User-defined nominal types are not `Copy` unless explicitly derived/implemented under Kero's safety rules.

Owning containers own their allocation and logically own their contained values, but this does **not** erase dependency metadata contained inside those values.

## 6. Initialization

Safe Kero never reads an ordinary uninitialized `T`.

Initialization state is tracked independently from ownership/access state.

`MaybeUninit[T]` (or its final spelling) represents storage that may not contain a valid initialized `T`.

Required operations conceptually include:

- allocate/obtain uninitialized storage;
- initialize once or overwrite according to the storage contract;
- prove/assume initialization at an unsafe boundary;
- move out of initialized storage;
- avoid dropping an uninitialized `T`.

Partial initialization of aggregates must be tracked so cleanup can destroy exactly the fields that became initialized before an error/early exit.

## 7. Accesses

Kero has two safe temporary access modes:

### Shared access

A shared access permits reads/projections that do not mutate the accessed storage through ordinary safe operations.

While live, it prevents conflicting exclusive mutation/invalidation of the same relevant storage.

Multiple overlapping shared accesses are allowed.

### Exclusive access

An exclusive access permits mutation and read access through the exclusive path.

While live, no conflicting shared or exclusive access to overlapping storage may be used.

Exclusive accesses are affine capabilities: they cannot be duplicated into overlapping live exclusive paths.

`mut` parameters/captures originate exclusive accesses subject to last-use/reborrow analysis.

## 8. Access lifetime

Access lifetime is determined by control-flow use, not merely lexical block extent.

The checker should end an access after its last relevant use on each path when no returned/stored dependent value extends that access.

Hard upper bounds include:

- destruction/move of the owner;
- end of the owner's storage lifetime;
- invalidating storage mutation;
- closure/task escape restrictions;
- foreign/provider contracts.

The analysis is flow-sensitive across branches and loops.

## 9. Reborrowing

A reborrow creates a derived access whose validity is bounded by the parent access.

Examples:

- passing a `mut` parameter to another `mut` call;
- creating a shared `Ref` from a `MutRef` temporarily;
- projecting a field from a whole-struct access;
- slicing a mutable span.

While an exclusive reborrow is active, the parent exclusive access cannot be used in a way that conflicts with the child.

After the child ends, the parent access becomes usable again when the checker can prove it remains valid.

Reborrow is a compiler semantic operation and normally needs no source keyword.

## 10. Dependency anchors and dependent values

A first-class non-owning view value carries a compile-time dependency set.

```text
Deps(v) = { anchors }
```

An anchor identifies storage/access whose continued validity is required by `v`.

Examples:

```text
Ref[T]
MutRef[T]
Span[T]
MutSpan[T]
Str
user-defined structs containing any of the above
```

Dependency metadata is structural and flows through aggregates, closures, optionals/results, and owning wrappers.

A dependent value may not escape a context that would allow any required anchor to become invalid first.

The compiler may infer a union of multiple anchors.

## 11. Disjointness

Two places are **disjoint** when their accesses cannot refer to overlapping storage bytes/objects according to Kero semantics.

The compiler may prove disjointness from:

- distinct struct/tuple fields;
- distinct enum payload states;
- distinct constant indices;
- statically provable range relations;
- checked split APIs;
- restricted unsafe/library contracts.

Dynamic indices are not presumed disjoint merely because they differ at runtime unless the program establishes that relation through a checked operation the compiler understands.

Disjointness is a positive proof fact used both for safety and optimization/noalias lowering.

## 12. Interior invalidation and stability

Some containers invalidate references when mutated (for example, a growable contiguous buffer may reallocate). Others provide stronger stable-address guarantees.

Kero should model this through library/compiler contracts rather than hard-coding every container.

Initially, a reference into a container's storage may conservatively depend on that storage root as a whole. Any operation marked as potentially invalidating the root conflicts while the dependent reference is live.

Later, stable/segmented containers can expose finer contracts when needed.

## 13. First-class safe references/views

Safe view values are dependency-tracked capabilities, not raw pointers with nicer names.

### `Ref[T]`

- shared access to one `T`;
- target is not owned by the ref;
- copying the ref does not copy `T` or perform RC;
- cannot outlive dependency anchors.

### `MutRef[T]`

- exclusive access to one `T`;
- affine/nonduplicable;
- target is not owned by the ref;
- may be reborrowed shared or exclusive according to checker rules.

### `Span[T]`

- shared contiguous range;
- includes length/extent semantics;
- bounds checked in safe indexing;
- dependency tracked.

### `MutSpan[T]`

- exclusive contiguous range;
- affine;
- can be safely split into disjoint subspans through checked operations.

These names remain candidate surface names, but the semantics should be stable before syntax.

## 14. Raw pointers

`RawPtr[T]` is fundamentally different from `Ref[T]`.

A raw pointer may participate in operations the safe checker cannot verify locally and therefore requires unsafe proof obligations.

Conceptually a raw pointer carries:

```text
RawPtr {
    address_or_offset
    provenance
    address_space
    type_interpretation
}
```

The physical machine representation may contain only address bits; provenance can be an abstract-machine property erased before code generation on conventional hardware.

### Provenance

Provenance identifies what storage authority a pointer derives from and constrains legal dereference/reconstruction.

A pointer created from an allocation/object retains provenance of that storage across legal pointer arithmetic and casts that preserve provenance.

Kero should not define arbitrary integer arithmetic as automatically manufacturing valid provenance.

### Nullability

Raw pointers are non-null by default if that remains the language direction. Nullable raw pointers use an explicit optional/nullable form.

This gives optimizers and APIs a useful invariant without requiring runtime checks after every pointer creation; unsafe constructors are responsible for satisfying it.

## 15. Addresses and pointer exposure

An integer-like machine address is not the same thing as a dereferenceable raw pointer.

Conceptual type:

```text
Addr
```

Operations:

```text
ptr.expose_addr() -> Addr
unsafe RawPtr.from_exposed_addr(...)
```

Exact names are open.

Pointer-to-address exposure may preserve enough hidden provenance relationship for a later reconstruction operation according to the final strict-provenance model; ordinary integer values themselves never imply dereference authority.

Kero should study Rust strict/exposed provenance and CHERI capability semantics before freezing the exact rules.

## 16. Address spaces

The semantic model must allow storage/pointers from different address spaces without exposing raw MLIR numeric IDs as source-language meaning.

Examples:

- ordinary CPU virtual memory;
- device global memory;
- shared/workgroup memory;
- constant memory;
- accelerator local memory;
- MMIO-special storage;
- future heterogeneous coherent/shared domains.

The source type model may eventually use a constrained compiler-known address-space parameter or typed wrappers. Normal application code should not carry address-space syntax unless it crosses one of these domains.

## 17. Volatile access

Volatile access is a compiler-observable access property used for MMIO and similar externally observable storage.

A volatile load/store:

- must not be removed as dead merely because the loaded value is unused or overwritten;
- must preserve the required source-level volatile ordering constraints relative to other volatile accesses according to the final memory model;
- does not imply atomicity;
- does not imply inter-thread synchronization;
- does not automatically create a hardware fence.

Safe device/register abstractions should build on narrow unsafe volatile primitives.

## 18. Atomics

Atomic operations belong to the later concurrency/systems profile but the abstract machine must reserve their semantics.

Use standard modern memory-order terminology:

- relaxed;
- acquire;
- release;
- acquire-release;
- sequentially consistent where supported/required.

No default memory order: callers choose explicitly.

Atomic operations establish inter-thread happens-before/synchronization relationships according to the Kero memory model, not ordinary borrow/dependency relationships alone.

Safe data-race freedom requires both ownership/access rules and correct atomic/synchronization abstractions for shared memory.

## 19. Traps

A **trap** is abnormal termination of the current Kero execution path for a non-recoverable condition.

Examples may include:

- bounds failure;
- integer overflow under checked arithmetic;
- explicit abort/trap;
- failed assertion;
- infallible allocation failure;
- invalid unwrap-like operation.

Portable Kero does not unwind ordinary stack frames through exceptions.

Unless a platform contract explicitly guarantees otherwise:

```text
typed Result/Optional control flow -> normal cleanup
trap/abort -> cleanup not guaranteed
```

This distinction must remain visible to optimization, FFI, and systems code.

`@no_trap` proves that no trap source is reachable through checked transitive calls.

## 20. Cleanup and destruction

Owned values with nontrivial `Drop` are destroyed exactly once on normal scope/function exits where ownership remains local.

Cleanup occurs for:

- normal block completion;
- early `return`;
- typed `Result`/Optional propagation;
- structured cancellation according to concurrency rules;
- explicit ownership teardown.

Cleanup is not guaranteed after a trap/abort unless a target/provider profile explicitly chooses a stronger behavior.

`defer` participates in the same normal cleanup schedule in LIFO order.

Drop/defer must not be fallible or suspending in the core model.

## 21. Evaluation order

Kero should retain deterministic source evaluation order:

- callee/receiver first;
- arguments left-to-right;
- binary left operand before right;
- struct fields in source order;
- scrutinee once before pattern testing;
- assignment destination place before right-hand value.

A backend may reorder only when the compiler proves the change unobservable under Kero's allocation, trap, volatile, atomic, provider, unsafe, and alias semantics.

This matters for human reasoning and makes generated-code repair more deterministic.

## 22. Unsafe obligations

Entering `unsafe` does not disable ordinary checking.

An unsafe operation creates one or more proof obligations.

Examples:

```text
Aligned(ptr, T)
Initialized(ptr, T)
WithinBounds(ptr, len)
ValidProvenance(ptr, storage)
ExclusiveFor(ptr, range)
ValidFor(anchor, duration)
AbiMatches(symbol, signature)
NoUnwindAcross(boundary)
Disjoint(a, b)
```

These are conceptual facts; actual diagnostic schemas may use stable identifiers and structured fields.

A safe wrapper is sound only if every outward value/access satisfies normal Kero invariants assuming its documented unsafe premises.

Compiler/tooling should expose an unsafe-obligation report.

## 23. FFI boundary

Foreign code is not assumed to obey Kero ownership/provenance rules automatically.

An FFI declaration/adaptor specifies:

- ABI/calling convention;
- layout expectations;
- pointer validity/nullability;
- input/output ownership;
- callback lifetime/capture;
- allocator/free responsibility;
- unwind/exception containment;
- threading/synchronization guarantees;
- initialization of out-parameters;
- whether pointers alias or are disjoint where required.

Provider shims translate foreign exceptions/panics/status into Kero typed errors or platform traps before ordinary safe Kero observes the operation.

## 24. Optimizer contract

The optimizer may exploit facts proven by the semantic analysis:

- exclusive access -> noalias over proven range/lifetime;
- immutable shared access -> no mutation through safe aliases during the relevant lifetime;
- non-null raw pointer type when guaranteed;
- alignment/layout facts;
- initialized value facts;
- bounds facts;
- no-trap/no-alloc summaries;
- address-space distinctions;
- protocol monomorphization;
- `Copy`/trivial-drop properties.

It may not invent stronger facts from backend defaults that Kero does not guarantee.

In particular:

- safe bounds checks cannot be removed without proof;
- pointer provenance cannot be discarded if doing so changes defined Kero behavior;
- volatile accesses remain observable;
- atomics preserve memory-order semantics;
- destructor/defer behavior remains correct;
- trap behavior is not silently converted into wrap/undefined behavior.

## 25. KIR implications

Typed semantic lowering before KIR must have enough information to validate all rules above.

KIR or its verified metadata should preserve facts required for cross-module checking and backend correctness, including:

- ownership/drop state;
- place/source mapping;
- dependent result contracts;
- access/noalias conclusions;
- explicit allocation/trap effects;
- pointer/address-space operations;
- volatile/atomic operations;
- unsafe assumptions/FFI contracts;
- source origin chains for diagnostics.

Abstract lifetime/dependency identities can erase once all consumers that require them have validated the contract.

## 26. Test obligations

The abstract machine should gain executable conformance probes for:

### Ownership/init

- partial struct initialization + error cleanup;
- move then reinitialize;
- exactly-once Drop across branches/loops;
- `MaybeUninit` safe/unsafe transitions.

### Borrow/dependency

- last-use shared access;
- last-use exclusive access;
- nested reborrow;
- branch-dependent reborrow;
- multi-source returned Ref/Span;
- dependent values nested through aggregates;
- container invalidation after reference last use.

### Disjointness

- distinct fields;
- checked split ranges;
- rejected overlapping mut spans;
- loop-carried disjoint segments.

### Raw provenance

- legal pointer arithmetic within storage;
- one-past behavior if supported;
- pointer/address exposure round-trip;
- rejected/unsafe arbitrary integer reconstruction;
- FFI-origin pointer attachment;
- CHERI-friendly capability-preserving cases.

### Volatile/atomics

- no elimination of volatile operations;
- correct x86-64/AArch64 atomic lowering;
- explicit memory order required;
- compiler fence vs hardware fence distinction.

### Trap/cleanup

- typed errors perform cleanup;
- traps do not promise cleanup;
- `@no_trap` rejects each reachable trap source;
- optimizer removal of provably impossible bounds/overflow checks.

## 27. Non-goals

This model does not require:

- user-written lifetime variables;
- runtime borrow checking;
- GC;
- implicit RC;
- capability-OS semantics in every pointer;
- a fixed physical representation for every safe reference;
- exposing compiler storage identities to source;
- defining Kero through LLVM undefined-behavior terminology.

## Summary

Kero's safety/performance foundation should be stated in terms of:

```text
storage
  -> places
  -> ownership + initialization
  -> shared/exclusive accesses
  -> dependencies
  -> safe views
  -> raw provenance
  -> volatile/atomic semantics
  -> cleanup/traps
```

That is a smaller and more extensible foundation than accumulating special rules for `borrow T`, `Span`, `Str`, `Box`, FFI pointers, iterators, MMIO, and future device references independently.
