# Atomic and concurrent memory model

Status: **active vNext design direction**.

Kero's ownership/access rules prevent data races in safe ordinary code, but systems software still needs atomics, lock-free structures, kernels, runtimes, shared ownership, device queues, and foreign synchronization. These operations need a precise language-level memory model rather than backend folklore.

## Decision summary

1. Safe Kero is data-race-free by construction.
2. A data race is undefined behavior and can arise only through a violated unsafe/interior-mutability/FFI concurrency obligation.
3. Kero adopts the standard sequenced-before / synchronizes-with / happens-before / per-atomic modification-order framework used by modern C++/Rust atomics, with Kero-specific provenance/access integration.
4. Initial memory orders are exactly `Relaxed`, `Acquire`, `Release`, `AcqRel`, and `SeqCst`.
5. Kero does **not** expose `Consume` initially.
6. Every atomic operation names an ordering; there is no implicit/default ordering.
7. The type checker rejects orderings invalid for the operation rather than trapping at runtime.
8. Compare-exchange has explicit success and failure ordering; failure ordering may not include release semantics and may not be stronger than the successful operation permits.
9. Atomic read-modify-write integer arithmetic wraps modulo the integer width; it does not inherit ordinary trapping arithmetic.
10. Volatile access/MMIO is distinct from atomic synchronization.
11. Pointer atomics preserve pointer provenance. `AtomicPtr[T]` is not modeled as `Atomic[USize]` plus casts.
12. Lock-freedom is a target/property contract, not assumed merely because a type is called atomic.
13. `@no_block`, interrupt/signal-safe, and hard realtime code may use only atomic operations whose target implementation is guaranteed lock-free (and otherwise satisfies the profile contract).
14. Kero defines compiler and thread fences separately; compiler barriers are not inter-thread synchronization.
15. Mixed-size/partially overlapping unsynchronized atomic accesses are invalid; safe APIs cannot construct them.
16. Memory reclamation for lock-free data structures is a separate ownership library problem (hazard pointers, epochs/RCU, etc.), not solved merely by atomic pointers.
17. The model is validated with litmus tests on at least x86-64 and AArch64 and mapped explicitly into KIR/backend atomics.

## Why use the established model

Acquire/release atomics and happens-before are imperfectly ergonomic but have decades of implementation, hardware, formalization, tooling, and systems experience.

Inventing a novel weak-memory model would create substantial risk with little user benefit. Kero can improve the API and its interaction with ownership/provenance while remaining compatible with the conceptual model understood by CPU/compiler engineers.

Rust currently states that its atomic orderings are the same as C++20 and exposes `Relaxed`, `Acquire`, `Release`, `AcqRel`, and `SeqCst`. Kero should use the same core ordering vocabulary initially.

C/C++ `memory_order_consume` is a warning. Production compilers historically failed to exploit the intended dependency ordering and commonly treated it as acquire; C++26 deprecates/defangs it. Kero should not add a source-level ordering whose optimization contract is not reliably implementable.

## 1. Data race definition

Two memory accesses **conflict** when:

- their byte ranges overlap; and
- at least one writes/modifies the location.

A data race occurs when conflicting accesses can execute concurrently, at least one is non-atomic, and neither happens-before the other.

A data race is undefined behavior.

Safe Kero prevents this through:

- exclusive `mut` access;
- `Send`/`Sync` transfer constraints;
- scoped synchronization/interior-mutability abstractions;
- atomic types for locations intentionally shared without exclusive ordinary access.

Unsafe code does not disable this rule. Unsafe code receives responsibility for preserving it.

General race conditions remain possible: two individually synchronized operations can still have scheduling-dependent semantics. Kero guarantees data-race freedom, not deterministic concurrent algorithms.

## 2. Sequenced-before and happens-before

Within one thread/task execution domain, Kero's abstract machine defines observable evaluation order and **sequenced-before** relationships.

Cross-thread synchronization adds **synchronizes-with** edges, including successful release/acquire relationships and synchronization primitives such as mutex unlock/lock.

**Happens-before** is the transitive relation derived from intra-thread sequencing and synchronization.

The compiler may reorder machine operations only when all observable Kero semantics and happens-before constraints remain satisfied.

This contract applies independent of LLVM or another backend's current optimizer implementation.

## 3. Per-atomic modification order

Each atomic memory location has one total modification order for writes/read-modify-write operations to that location.

`Relaxed` does not mean operations may see physically impossible torn histories: the operation remains atomic and respects the location's modification-order constraints.

The precise read-from/coherence rules should be written in the eventual formal model against the chosen C++20/Rust-compatible base, rather than re-described informally in every library document.

## 4. Memory orders

Initial source enum/concept:

```text
enum MemoryOrder:
    Relaxed
    Acquire
    Release
    AcqRel
    SeqCst
```

No `Consume`.

### Relaxed

Guarantees atomicity/coherence of the atomic location but creates no general synchronization edge for surrounding non-atomic memory.

### Acquire

For an applicable load/read side, prevents later operations from being observed before the acquire and can synchronize with a release that supplied the observed value/release sequence.

### Release

For an applicable store/write side, orders earlier operations before the release and can synchronize with a corresponding acquire.

### AcqRel

Combines acquire semantics for the read side and release semantics for the write side of an RMW operation.

### SeqCst

Includes the appropriate acquire/release semantics plus participation in a single sequentially consistent order visible consistently to all threads, subject to the formal model.

## 5. No default ordering

Require:

```text
ready.load(order: Acquire)
ready.store(true, order: Release)
counter.fetch_add(1, order: Relaxed)
```

Do not permit:

```text
ready.load()
```

with an implicit `SeqCst` or `Relaxed` default.

Reasons:

- choosing an ordering is part of a concurrent algorithm's proof;
- silently defaulting to `SeqCst` can hide unnecessary cost and then invite unsafe “optimization” edits later;
- silently defaulting to `Relaxed` is dangerously weak;
- explicit order names are small compared with the complexity of the surrounding lock-free code.

Higher-level synchronization libraries hide these orderings internally; ordinary application code should rarely manipulate raw atomics.

## 6. Operation/order validity

The checker rejects semantically invalid orderings.

Examples:

- load: `Relaxed`, `Acquire`, `SeqCst`;
- store: `Relaxed`, `Release`, `SeqCst`;
- RMW: all five where the operation meaning permits;
- fences: only orders with defined fence semantics according to the finalized model.

Do not make invalid combinations runtime panics. The ordering is normally a compile-time enum value and should be statically checked.

If an ordering is selected generically/dynamically, either constrain the accepted subset in the type/API or perform an explicit checked dispatch before invoking the intrinsic; raw atomic primitives themselves remain statically valid.

## 7. Compare-exchange

Conceptual API:

```text
value.compare_exchange(
    expected,
    desired,
    success: AcqRel,
    failure: Acquire,
)
```

The success ordering controls the successful read-modify-write.

The failure ordering controls the load performed when comparison fails.

Failure ordering cannot have release semantics because no write occurred. The compiler validates the allowed relation between success/failure orderings.

Provide strong and weak forms where hardware/codegen benefits justify spurious failure in retry loops:

```text
compare_exchange
compare_exchange_weak
```

The return value should make the observed value explicit, preferably through `Result[old, observed]`-like semantics rather than bool + out-parameter.

Exact library shape remains open.

## 8. Atomic arithmetic

Ordinary Kero integer arithmetic traps on overflow unless an explicit wrapping/saturating/checked operation is chosen.

Atomic RMW arithmetic is different:

```text
counter.fetch_add(delta, order: Relaxed)
```

must map to one indivisible hardware/runtime RMW. Inserting a trapping pre-check would not be equivalent because another thread can change the value between check and update.

Therefore atomic integer RMW arithmetic uses modulo/two's-complement wrapping semantics defined by the integer width.

Algorithms requiring overflow invariants use compare-exchange loops or another synchronization strategy and check the observed current value explicitly.

## 9. Atomic type family

Initial standard surface should prefer compiler-known atomic storage types for representations actually supported by the target/runtime:

```text
AtomicBool
AtomicI8 ... AtomicI64/... as target supports
AtomicU8 ...
AtomicISize
AtomicUSize
AtomicPtr[T]
```

Whether this is later generalized to `Atomic[T] where T: AtomicValue` is a library/surface question, not a semantic requirement.

Do not make arbitrary structs atomically load/store merely because their size happens to match a machine CAS instruction. Representation validity, padding, provenance, target support, and compare semantics must all be defined first.

## 10. Atomic pointers preserve provenance

A pointer's numeric address and its dereference provenance are distinct in Kero's abstract machine.

Therefore:

```text
AtomicPtr[T]
```

stores/loads a raw pointer value while preserving its abstract provenance according to the pointer memory model.

It is **not** semantically equivalent to:

```text
AtomicUSize
```

plus integer casts.

Explicit address exposure may convert a pointer to `Addr`/`USize` for hashing/tagging protocols, but reconstruction of dereference authority follows the unsafe exposed-provenance rules.

Pointer-tagging APIs should eventually provide provenance-preserving address-mask/map operations where the hardware/model permits them instead of encouraging integer round trips.

## 11. Atomic pointer equality and ABA

Atomic CAS compares the representation/value appropriate to the atomic pointer model, but equality of an observed address does not prove that the same logical object lifetime persists.

Allocator reuse creates the classic ABA problem.

Kero's storage identity/provenance model helps diagnose/formalize this but cannot automatically make every lock-free algorithm ABA-safe.

Libraries use appropriate techniques:

- version/tag counters;
- hazard pointers;
- epoch/RCU reclamation;
- deferred reclamation;
- stable/non-reused nodes where suitable.

The type system should not claim more than it can prove.

## 12. Memory reclamation is separate

An atomic raw pointer can prevent a data race while still allowing use-after-free if the pointee is reclaimed concurrently.

Therefore safe lock-free containers require a reclamation strategy integrated with ownership.

Potential standard-library families include:

- hazard-pointer domain;
- epoch domain;
- RCU-like read domain for kernels/runtime profiles;
- shared ownership where RC cost is appropriate.

These are explicit library domains. Kero should not hide a global epoch/GC runtime behind `AtomicPtr`.

## 13. Lock-free versus merely atomic

Some targets implement an atomic width using a hidden runtime lock.

That may satisfy ordinary atomic semantics but is unacceptable for:

- interrupt handlers;
- signal handlers;
- hard realtime code;
- freestanding code without the runtime lock implementation;
- `@no_block` contexts.

The target/compiler exposes a compile-time property such as:

```text
AtomicU64.is_always_lock_free
```

Exact spelling open.

APIs can require a lock-free atomic capability. The compiler rejects a target where the requirement cannot be met rather than silently lowering to a lock.

A runtime `is_lock_free` query may also be useful on architectures where CPU features determine availability, but compile-time contracts need a conservative guaranteed answer.

## 14. Fences

Provide distinct concepts for:

### Thread fence

Creates the appropriate inter-thread ordering constraints when paired with atomic operations according to the memory model.

```text
atomic_fence(order: SeqCst)
```

### Compiler fence

Constrains compiler reordering in scenarios such as interaction with signal/interrupt machinery or externally observed memory, but does not itself emit/guarantee an inter-core synchronization fence.

```text
compiler_fence(order: ...)
```

Exact accepted order vocabulary can be narrower than atomic thread fences if the semantics warrant it.

Do not use `volatile` as a compiler fence or a thread synchronization primitive.

## 15. Volatile and MMIO are separate

`volatile` means the access itself is observable and must occur with the specified width/order relative to other explicitly ordered volatile operations according to the platform contract.

It does **not** make an operation atomic or establish happens-before between CPU threads.

MMIO additionally requires:

- address-space/device semantics;
- access widths/alignment supported by the device;
- possibly architecture-specific barriers around device transactions;
- explicit unsafe/platform authority.

The normal atomic memory model should not be overloaded to describe device ordering.

## 16. Mixed atomic/non-atomic access

Safe code does not expose an atomic location through arbitrary ordinary mutable references while concurrent atomic access exists.

Unsafe code may temporarily reinterpret/storage-share only under a precisely documented synchronization contract.

Conflicting unsynchronized atomic and non-atomic accesses form a data race and are undefined behavior.

Concurrent reads that are both truly non-writing may be allowed where the abstract model permits, but public safe APIs should prefer one coherent access mode rather than relying on subtle mixed-mode exceptions.

## 17. Mixed-size overlapping atomics

Partially overlapping concurrent atomic accesses of different sizes are not a portable safe primitive.

Kero should follow the conservative rule used by Rust's atomic model: unsynchronized atomic accesses must either be disjoint or access the same atomic memory location with a compatible exact width/representation.

Packed data structures needing subfield atomics use one backing atomic integer and mask/CAS operations rather than overlapping atomics.

## 18. Interior mutability primitive

Safe locks/atomics/cells require a compiler-recognized escape from the rule that shared access implies immutable storage.

Kero should have one small unsafe interior-mutability representation primitive (conceptually analogous to `UnsafeCell`) on which safe synchronization types are built.

Ordinary structs cannot simply mark arbitrary shared fields mutable without going through a type whose API establishes the synchronization/exclusivity contract.

This keeps the optimizer's shared-reference assumptions and the safe concurrency model aligned.

## 19. Send and Sync interaction

`Send` means owned transfer to another concurrent domain is permitted.

`Sync` means shared access to a value from multiple concurrent domains is permitted.

Atomic types and synchronization containers implement/derive these properties according to their payload and invariants.

Raw pointers are not automatically `Send`/`Sync` merely because the address bits fit in a word. A wrapper that transfers foreign/shared pointer authority across threads states an unsafe conformance obligation.

## 20. Evaluation order and compiler transformations

Kero's normal expression evaluation order is specified by the language. Atomics add ordering edges but do not make unrelated expression order unspecified.

The optimizer may:

- remove redundant ordinary loads/stores when alias/access rules permit;
- reorder ordinary operations where happens-before/observable semantics permit;
- lower atomics to target instructions/runtime calls consistent with their ordering;
- combine transformations only if they preserve atomic modification order and Kero's abstract-machine behavior.

The optimizer may **not** infer that an atomic is effectively non-atomic merely because whole-program analysis currently sees one thread if doing so would change externally observable/FFI semantics or violate the documented atomic contract.

## 21. Signals and interrupts

Signals/interrupts need a profile-specific subset.

At minimum:

- only guaranteed lock-free atomics are admissible where blocking/runtime locks are forbidden;
- operations used between normal code and an interrupt/signal handler must have an ordering proven appropriate to that platform model;
- compiler fences may be needed for same-thread signal ordering;
- device interrupt/MMIO ordering additionally follows architecture/platform rules;
- allocation, ordinary mutexes, and non-reentrant foreign calls are rejected in stricter handler profiles.

Do not pretend standard user-thread atomics completely define hardware interrupt semantics.

## 22. KIR representation

KIR atomic operations explicitly encode:

- atomic location/place/provenance;
- width and alignment;
- operation kind;
- memory order;
- compare-exchange success/failure order;
- volatility separately;
- address space;
- target lock-free requirement when source semantics demand it.

Backend lowering must preserve these fields. Optimization passes operate on semantic KIR atomic nodes rather than rediscovering order from source/library calls.

## 23. Formalization and testing

Before stability, Kero should specify the concurrent subset with an executable/formal model compatible with the chosen C++20/Rust-style base.

Required tests include classic litmus patterns:

- message passing release/acquire;
- store buffering;
- load buffering;
- IRIW/SeqCst cases;
- RMW release sequences;
- compare-exchange failure paths;
- fences;
- publication of pointer + initialized payload;
- lock-free stack/queue reclamation examples;
- mixed-size rejection;
- data-race sanitizer integration.

Run generated native litmus suites on x86-64 and AArch64, and differential-check IR/backend ordering constraints.

## Open items

Do not prematurely freeze:

1. exact atomic type naming/generic wrapper surface;
2. whether `AtomicI128/U128` are standard on targets without guaranteed native lock-free support;
3. precise pointer-tagging convenience APIs;
4. standard hazard/epoch/RCU library design;
5. weak-CAS naming and result type;
6. interrupt-profile syntax;
7. whether some high-level synchronization APIs expose simpler order policies rather than raw `MemoryOrder`.

The **memory model and five-order vocabulary** can be decided now even though these APIs remain open.
