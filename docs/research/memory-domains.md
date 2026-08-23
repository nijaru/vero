# Memory domains — sharing, arenas, cycles, and high-level applications

Status: **active vNext design direction**.

Kero's affine ownership model is a strong default for deterministic systems code,
but a general-purpose language also needs an answer for persistent shared data,
large object graphs, caches, GUI/runtime graphs, compilers, games, servers, and
cyclic structures.

The wrong answer is to force one global memory-management strategy onto every
program. Kero should keep ordinary ownership deterministic and expose **explicit
memory domains** for cases whose lifetime topology genuinely differs.

## Decision summary

Kero should support a small family of explicit memory-management strategies that
reuse the same type/access/dependency model:

1. **ordinary affine ownership** — default; deterministic destruction, no hidden
   tracing or reference counting;
2. **shared ownership** — explicit `Shared[T]` / `Weak[T]`-like handles for
   relatively sparse sharing and acyclic/weakly cyclic topologies;
3. **arenas/regions** — explicit owner objects for graphs whose objects share a
   coarse lifetime; references into the domain are dependent on that owner;
4. **optional tracing domains** — explicit runtime-owned domains for genuinely
   cyclic, independently reclaimed graphs where tracing GC is the appropriate
   local tradeoff;
5. **foreign/device domains** — allocator/device/FFI-owned storage admitted via
   typed providers and unsafe provenance establishment.

The core language does **not** acquire mandatory GC, implicit ARC, or a second
borrow syntax. Domain handles are ordinary owned values and views into them use
the same dependency/projection machinery as everything else.

## Why `Shared[T]` alone is insufficient

Reference counting is useful when ownership is mostly tree-shaped with limited
sharing. It provides prompt reclamation and deterministic release when counts
reach zero.

But universal ARC has two fundamental costs:

- retain/release traffic becomes part of ordinary value manipulation and can
  require atomic operations across threads;
- strong cycles are not reclaimed automatically.

Swift demonstrates the ergonomic benefit and the cycle cost of pervasive ARC.
Its language guide requires programmers to break strong cycles using `weak` or
`unowned` relationships. That is manageable in many object models but is not a
property Kero should silently impose on every ordinary value.

Reference:
- <https://docs.swift.org/swift-book/documentation/the-swift-programming-language/automaticreferencecounting/>

Koka's Perceus is important prior art for making reference counting much cheaper.
Precise RC plus borrow inference and reuse can eliminate many increments,
decrements, and allocations, and enables functional-but-in-place updates.
However, Koka's strongest garbage-free result assumes cycle-free data; Koka's
own documentation notes that cycles are restricted by its mostly functional
semantics.

References:
- <https://koka-lang.github.io/koka/doc/book.html>
- <https://doi.org/10.1145/3453483.3454032>

Kero should absolutely use **Perceus/Lean-style RC optimization techniques** for
explicit shared ownership where applicable, but should not turn that into an
implicit source ownership model.

## Why universal tracing GC is also insufficient

Tracing GC is excellent for arbitrary cyclic graphs and significantly reduces
programmer lifetime burden. That is why Java, Go, C#, OCaml, and many application
languages are productive.

It has a different systems contract, however:

- the runtime must know and scan roots/pointers;
- memory reclamation consumes CPU proportional to live graph structure;
- collectors trade CPU for additional memory/headroom;
- write/read barriers may be required depending on the collector;
- collection/scheduling can affect latency;
- freestanding and hard real-time targets may not have a suitable runtime.

Go's official GC guide explicitly models the CPU/memory tradeoff and documents
remaining latency sources even with a highly concurrent collector.

Reference:
- <https://go.dev/doc/gc-guide>

Therefore Kero should not make a tracing heap part of ordinary value semantics.
It should make tracing a **local runtime domain** a program explicitly chooses
where that topology is worth the cost.

## 1. Default: ordinary owned values

The default remains:

```text
let value = T.new(...)
```

A non-`Copy` owned value has one current owner. Ownership can transfer. On every
normal safe lifetime end it is deterministically destroyed unless ownership was
transferred.

This path has:

- no implicit reference counts;
- no tracing root registration;
- no collection pauses;
- no runtime liveness checks;
- no hidden heap placement requirement.

The compiler may optimize placement, scalarize values, and infer reuse while
preserving this semantic contract.

## 2. Explicit shared ownership

A source-visible shared owner is useful for:

- immutable/persistent shared subtrees;
- caches and intern tables;
- callback/service ownership where one object has several genuine owners;
- cross-task immutable objects;
- long-lived shared configuration;
- graphs whose cycles can be explicitly weak.

Conceptual types:

```text
Shared[T]
Weak[T]
```

The exact names are provisional.

### Contract

`Shared[T]` is an **owning** handle to a reference-counted allocation/domain
object. Copying/cloning a `Shared` handle changes the ownership count and is
therefore never an implicit `Copy` operation unless a future profile can prove
it has no observable/runtime cost and source semantics still expose sharing.

A temporary `Ref[T]` borrowed from a live `Shared[T]` does **not** need to bump
its count per borrow. Its dependency is tied to the source shared-owner handle;
the checker keeps that handle alive while the reference remains live.

This is important: Kero should optimize the common pattern

```text
shared owner -> many temporary borrows
```

rather than requiring retain/release on every function call as pervasive ARC can.

### RC optimization

KIR should make share-count operations explicit enough for whole-function and
cross-module optimization:

- eliminate paired retain/release operations;
- borrow instead of incrementing for nonescaping calls;
- propagate uniqueness when the count is known to be one;
- use uniqueness to enable in-place update/reuse;
- avoid atomic counts when the value is proven executor/thread-local;
- promote to atomic/shared count only at a visible transfer boundary.

Perceus and Lean provide strong evidence for this optimization direction, even
though Kero's general mutable language cannot assume all data is cycle-free.

### Cycles

`Shared` strong cycles are not magically collected. They must be broken with
`Weak`, explicit graph teardown, a region/domain lifetime, or a tracing domain.

Kero tooling should provide a **shared-cycle analyzer** for common ownership
cycles and closure capture cycles. This is especially valuable because Swift's
experience shows that closure/object cycles are easy to create even in a mature
ARC ecosystem.

Do not add an implicit cycle collector behind `Shared` unless its cost becomes
part of the type/domain contract; doing so would make reclamation behavior
unpredictable.

## 3. Arenas and lifetime regions

Many apparent graph-lifetime problems become simple when a group of objects
naturally dies together:

- compiler ASTs/IR;
- request/query working sets;
- game-frame scratch state;
- parsers;
- database transactions;
- packet-processing batches;
- kernel boot/init structures;
- temporary graph algorithms.

An explicit `Arena`/`Region` owner can own the storage for many objects. Values
inside the domain can refer to each other freely subject to access rules, while
all views carry a dependency on the arena/domain owner.

Conceptually:

```text
let arena = Arena.new()
let node = arena.make(Node { ... })
```

`node` is a dependent handle/view into `arena`, not an independent heap owner.
It cannot outlive the arena because the normal Kero dependency checker already
knows that edge.

### No region lifetime syntax

Do not add `'arena` parameters or named region lifetimes to ordinary user source.
The arena handle is the anchor. Dependency propagation handles returned views,
aggregates, and closures just as it does for `Span`.

### Destruction policies

Different arena workloads need different cleanup costs, so one monolithic arena
contract is undesirable.

Useful explicit policies include:

- **dropless/bump**: members must have trivial destruction; ending the arena
  releases storage in bulk with minimal bookkeeping;
- **tracked-drop**: the arena records initialized resource-bearing members and
  destroys them in a deterministic documented order before bulk release;
- **recyclable/slab**: individual slots may be returned/reused while the domain
  remains alive.

These are library/provider strategies over the same dependency model. A program
using `@no_alloc` can use caller-provided/fixed-capacity arena storage if the
provider contract proves it.

## 4. Isolated ownership domains

Project Verona provides useful research pressure here. Verona organizes object
graphs into regions with controlled ownership and local memory-management
strategies, allowing memory-management costs to stay local to a region rather
than global to the process.

References:
- <https://www.microsoft.com/en-us/research/project/project-verona/>
- <https://arxiv.org/abs/2309.02983>

Kero should borrow the **locality** idea without importing Verona's full
reference-capability vocabulary.

A future domain abstraction may own an internal graph and expose only scoped
shared/exclusive access to that graph. This is particularly attractive for:

- actor/service state;
- plugin sandboxes;
- database shards;
- UI document graphs;
- ECS/world state;
- isolated scripting runtimes.

Moving an entire domain between executors can be much cheaper and easier to
prove than proving `Send` for every arbitrary internal alias individually.

This should remain a library/runtime abstraction built on ownership + access
capabilities until workloads prove new source syntax is required.

## 5. Optional tracing domains

For arbitrary long-lived cyclic graphs with independent deletion, explicit weak
edges can be the wrong abstraction. Kero should leave room for an **optional
tracing memory domain**.

Working conceptual form:

```text
let graph = TraceDomain.new()
let a = graph.make(Node(...))
let b = graph.make(Node(...))
a.connect(b)
b.connect(a)
```

Exact source/API design is intentionally not frozen.

### Critical rule: tracing does not redefine Kero cleanup

A tracing collector may reclaim objects at nondeterministic times. Therefore a
trace-managed object must not rely on nondeterministic finalization to release
external resources.

Initial design rule:

> Objects whose reclamation is controlled solely by tracing must have trivial
> deterministic destruction with respect to external Kero resources.

Files, locks, transaction guards, GPU queues, kernel handles, and similar
resources remain ordinary owned values with explicit deterministic lifetime.
A trace-managed graph may *refer to* such a resource through a separately owned
service/domain, but its GC finalizer is not the authority that eventually closes
that resource.

This avoids Java/C#-style finalizer/dispose duality and preserves the simple Kero
resource rule.

### Trace metadata

The compiler can derive trace descriptors for eligible structs/enums containing
trace-managed references. Manual unsafe tracing metadata should be rare and
locally auditable.

Tracing roots and barriers are part of the domain/runtime contract and must be
visible in effect/lowering metadata. A type cannot silently become traced merely
because a library changes implementation.

### Collector strategy is domain-local

A hosted runtime could provide multiple domain implementations over time:

- stop-the-world region collector;
- incremental/concurrent tracer;
- actor/domain-local collector;
- mark-sweep for rare graph cleanup;
- arena plus occasional tracing of unreachable subgraphs.

The source contract identifies the domain strategy/capabilities needed; Kero
source does not pretend every collector has the same latency or synchronization
properties.

## 6. Lessons from Pony ORCA

Pony's ORCA work demonstrates that a type system can make GC significantly more
local and reduce barriers by combining isolation/reference information with
runtime collection. It provides important evidence for co-designing domain
ownership and reclamation rather than assuming a process-global collector.

Reference:
- <https://www.ponylang.io/learn/papers/>

Kero should borrow the principle, not Pony's everyday capability lattice. A
trace domain or isolated service domain can expose ordinary shared/exclusive Kero
access at its boundary while using richer runtime bookkeeping internally.

## 7. Why not generational-reference checks as the default

Vale explores generational references: references carry/check a generation so a
use after deallocation traps rather than accessing stale memory. This supports
very flexible graphs without reference counting or tracing, and is useful
research.

References:
- <https://vale.dev/vision/safety-generational-references>
- <https://vale.dev/guide/references>

Kero should not use this as the ordinary safe-reference model because:

- dereference checks are a runtime safety cost unless proven away;
- memory reuse requires generation metadata/storage discipline;
- its region/borrow-check optimizations are themselves still an active research
  direction rather than a mature production baseline;
- Kero can express most ordinary zero-cost relationships statically through the
  place/dependency model.

Generational handles remain an interesting **library/runtime technique** for
slabs, entity IDs, handles crossing dynamic plugin boundaries, and defensive
foreign APIs. They need not define normal Kero references.

## 8. Sharing and concurrency

Memory management strategy and concurrency are orthogonal.

- an affine value may be `Send`;
- a `Shared[T]` handle may be transferable when its representation and `T`
  satisfy the required concurrency contract;
- an arena may be executor-local or may transfer as a whole;
- a tracing domain may be single-thread confined, synchronized, or
  concurrently collected;
- none of these properties are inferred merely from “heap allocated”.

A shared owner that crosses workers may require atomic ownership bookkeeping.
The compiler/runtime may use cheaper non-atomic bookkeeping until the actual
cross-domain transfer, provided observable source behavior is preserved.

## 9. Shared mutation

`Shared[T]` does not automatically make arbitrary mutation safe.

Mutable access to shared ownership uses ordinary Kero synchronization/interior
mutability:

```text
Shared[Mutex[T]]
Shared[AtomicState]
actor/domain-owned T
```

or an explicit domain API that serializes exclusive access.

Avoid baking `Arc<Mutex<T>>` into every shared abstraction. Immutable sharing,
executor confinement, actor/domain isolation, copy-on-write, and synchronized
sharing are distinct strategies and should remain composable.

## 10. Copy-on-write and uniqueness

Kero should make **uniqueness facts** usable by libraries/optimizers without
making copy-on-write hidden language semantics.

A shared or persistent container may explicitly define copy-on-write behavior.
When the compiler/runtime proves one owner, mutation can occur in place; when
shared, the API performs the declared clone/allocation.

The possible allocation is part of the operation's effect contract, so
`@no_alloc` rejects a COW mutation unless uniqueness is statically/provably
sufficient to eliminate copying.

This captures much of Swift/Koka's ergonomic/performance benefit while keeping
cost visible.

## 11. Cycles in closures and callbacks

Escaping closures are ordinary owning values. Their captures participate in the
same sharing/domain rules.

Kero should provide diagnostics when an owning closure is stored into an object
that it strongly captures through `Shared`, creating a probable cycle.

The compiler can surface an ownership graph slice such as:

```text
Service.shared -> callback -> Service.shared
```

and suggest:

- capture a temporary dependent `Ref` if the closure is nonescaping;
- use `Weak` for an intentionally non-owning back edge;
- move the graph into an arena/domain;
- choose a tracing domain if cycles are intrinsic.

Do not silently weaken a strong capture merely to avoid a leak.

## 12. Standard-library guidance

The stdlib should make the lifetime topology visible in type names/constructors:

```text
Box[T]             # one owning allocation
Shared[T]          # shared-counted ownership
Weak[T]            # non-owning shared back-edge
Arena               # bulk-lifetime owner
TraceDomain         # optional cyclic tracing domain
Ref[T] / Span[T]   # non-owning dependent views
```

Names are provisional; the distinctions are not.

There should not be a generic `Object` class whose instances silently use one of
these strategies.

## 13. Allocation effects

All domain allocation remains visible to the effect system.

- constructing an arena/domain may allocate;
- `Shared.new` allocates unless storage is supplied;
- `arena.make` consumes arena capacity;
- trace-domain allocation is an allocation effect;
- reference-count updates are not “allocation” but are visible in cost/lowering
  inspection;
- fixed-capacity/provider-backed variants can satisfy `@no_alloc` when proven.

The compiler's cost report should distinguish at least:

- owning allocation;
- retain/release/shared-count operation;
- tracing/barrier/root operation;
- bulk region allocation/reset;
- possible COW clone.

This is useful to both humans and agents deciding whether an abstraction is
appropriate on a hot path.

## 14. Interoperability

Foreign ownership must map explicitly to one of Kero's lifetime strategies.

Examples:

- C returns a caller-owned pointer -> Kero owning wrapper with explicit foreign
  destructor;
- Objective-C/Swift object -> explicit foreign ARC handle/provider;
- Python/JVM object -> opaque runtime-rooted handle;
- GPU allocation -> device-domain owner;
- mmap -> mapped-region owner whose views depend on mapping lifetime.

Do not pretend a foreign shared object is an ordinary affine Kero value merely
because its handle is pointer-sized.

## 15. High-level application ergonomics

The intended application programming story is not “manually thread lifetimes
through every graph”. Most ordinary business/application data can remain owned
value trees plus explicit collection ownership. Where identity/sharing is
needed, the programmer chooses a domain once at the architectural boundary.

Examples:

- request model: ordinary owned structs/lists;
- immutable global config: `Shared[Config]` + cheap borrowed refs;
- compiler AST: arena;
- GUI document graph with cycles: trace/isolated domain;
- async service resources: ordinary owned supervisor/service handles;
- entity registry: slab/generational handles;
- persistent functional tree: explicit shared ownership with uniqueness/reuse
  optimization.

This should be substantially easier than forcing Rust's most general borrow
patterns onto every application, without imposing a global GC/ARC runtime on
systems code.

## 16. Compiler optimizations inspired by Perceus

Even though Kero does not use automatic RC for all values, several Perceus
techniques should be generalized in KIR:

1. infer when a shared handle can be borrowed instead of retained;
2. track uniqueness of owned/shared aggregates;
3. recycle dead allocation storage for a same-shape result when legal;
4. turn functional rebuilds into in-place updates when uniqueness and semantics
   prove it;
5. specialize drop/release paths for known ownership state;
6. keep thread-local ownership counts non-atomic until transfer.

These are optimizer opportunities, not source semantics. A program does not
become dependent on an optimization to be correct.

## 17. Acceptance workloads

Before stabilizing the memory-domain story, implement and compare:

1. immutable persistent tree with shared subtrees;
2. compiler AST in a dropless arena;
3. AST with resource-bearing nodes in tracked-drop arena;
4. cyclic GUI/document graph in tracing domain;
5. cache with `Shared` + `Weak` back references;
6. callback ownership cycle diagnostic;
7. executor-local shared object promoted to cross-worker ownership;
8. COW buffer whose mutation becomes allocation-free under proven uniqueness;
9. slab/entity store using generational handles;
10. mmap owner with dependent views;
11. optional traced graph referencing separately owned external resources;
12. compare Kero implementations against Rust `Box/Rc/Arc/arena`, Swift ARC,
    Go GC, and Koka-style immutable/shared workloads on source complexity,
    allocations, atomic count ops, memory, throughput, and tail latency.

## 18. Current decision

The language core remains **affine and deterministic**.

The important addition is architectural rather than syntactic:

> Kero supports multiple explicit memory-lifetime domains that all plug into one
> ownership/access/dependency system. Shared RC, bulk arenas, and optional
> tracing are tools selected by data topology, not competing global language
> modes.

This gives Kero a credible high-level application story without compromising its
kernel/DSP/realtime cost model.