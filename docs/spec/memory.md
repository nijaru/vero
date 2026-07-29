# Memory

## Model

Kero is an affine, ownership-based language with deterministic destruction and
lexically scoped allocation regions. Safe code has no tracing GC, no implicit
reference counting, and no runtime use-after-move checks.

The model has three ownership conventions:

- a parameter is a shared borrow by default;
- `mut` is an exclusive borrow;
- `owned` transfers ownership.

`Copy` values duplicate implicitly. Every other value moves when assigned or
passed to an `owned` parameter. `consume(value)` makes a move explicit at a
call boundary. An owned use of a `Copy` value therefore copies and leaves the
source usable; `?` follows that ordinary rule. `consume(copy_value)` is
rejected as redundant. Nominal authority and resource types remain affine even
when their representation is physically small.

A named non-`Copy` place passed to an `owned` parameter or owned receiver must
use `consume(place)` at the call site. Fresh temporaries move directly. Plain
assignment, return, struct/enum assembly, and `[owned capture]` are already
syntactically visible transfer sites and do not add another marker. This keeps
destructive calls readable without putting ownership sigils on every value use.

```text
fn inspect(data: Buffer):              # shared borrow
    print(data.len)

fn clear(data: mut Buffer):            # exclusive borrow
    data.clear()

fn into_bytes(file: owned File) -> List[Byte]!IoError:
    file.read_all()
```

## Invisible lifetimes, explicit API contracts

Lifetimes are compiler-internal. Kero exposes no lifetime syntax in v0. The
compiler infers local borrow lifetimes and explains failed proofs with the
borrow origin, last use, and blocking use. Multi-source hidden-provenance
sufficiency is an evidence gate, not a promise that lifetime syntax will never
be considered.

### Local access model (v0)

The checker uses last-use reasoning on every control-flow path. A local borrow
ends at the last use of that borrow on that path, subject to these hard bounds:

- a call implicitly reborrows a place for the duration of the call;
- mutable calls use two-phase exclusivity: receiver/place evaluation reserves
  the exclusive access, shared reads needed to evaluate later arguments remain
  legal, and the exclusive borrow activates at call entry;
- distinct struct and tuple fields are disjoint places;
- dynamic indices are not assumed disjoint; checked splitting APIs are required,
  while constant-disjoint indices may be accepted only when the compiler proves
  the disjointness;
- a closure borrow lasts through the invocation and through any boundary where
  the closure is stored;
- an `async let` or task-group capture lasts through its await or join boundary;
- leaving a lexical region is an absolute upper bound for every borrow into it.

Diagnostics must name the borrow origin, its last use, the conflicting use, and
one local repair (for example, a shorter scope, `split_at_mut`, a copy, or an
owned transfer). The checker may be conservative, but it must not silently
clone, allocate, or weaken an ownership proof to make a program pass.

That does not permit ambiguous public APIs. In v0, a borrowed return may be
anchored only to `self` or to the sole borrowed input that can carry the
returned value's provenance. Scalar indices, flags, and configuration values
do not become competing anchors merely because parameters are borrowed by
default. A function with multiple provenance-carrying borrowed inputs must
return an owned value, select an input before the API boundary, or wait for a
later, explicit transfer feature.

```text
fn first(items: Span[T]) -> borrow T?:
    items.get(0)

fn User.name(self) -> borrow Str:
    self.name.as_str()

# Invalid in v0: the returned borrow could come from either argument.
# fn choose(a: Str, b: Str) -> borrow Str:
```

User-defined stored `borrow` or `mut` fields are rejected in v0; stored fields
are owning by default, with an explicit `owned` marker permitted only as
redundant documentation. `Str` and `Span[T]` are standard-library view types
with compiler-known hidden lifetime relationships and are the only stored-view
exceptions. A user-defined struct may therefore contain a `Str` or `Span[T]`
field, but that exception does not make the aggregate a general multi-input
borrow-return carrier.

Any value that contains views carries the union of their provenance anchors,
including through tuples, enums, containers, boxes, shared owners, and nested
user-defined aggregates. A returned value may contain views only when that
union is empty or is anchored to `self` or the single permitted borrowed input;
multiple external anchors are rejected as an ambiguous borrowed return
(`O4103`). Constructing an owning wrapper does not erase view provenance. This
prevents a `List[Str]` or record with fields from different inputs from
smuggling a multi-source borrow through an otherwise owning return type. A
cursor-tied borrowed associated item remains deferred, so callback-style
zero-copy is the current safe escape hatch while the general iterator design
is still open. This keeps ordinary APIs readable while avoiding unnameable,
cross-module borrow contracts.

Low-level libraries may eventually construct a safe view from raw storage, but
the constructor must cross an audited `unsafe` boundary that records the view's
provenance, access mode, and disjointness obligations. The initial
`split_at_mut` implementation is compiler-known; this boundary is the future
portable way for third-party libraries to build equivalent safe abstractions
without adding lifetime syntax or compiler-specific patches.

## Allocation

Allocation uses the reserved, lexically active `alloc: Alloc` provider. The
default heap provider is active in ordinary code, so allocating functions do
not repeat `using alloc: Alloc` in every signature. Allocation remains visible
in the compiler's effect summary, and `@no_alloc` turns that summary into a
checked public guarantee.

`with alloc = provider:` temporarily replaces the active allocator, while
`region name:` creates a bounded provider and installs it for that block.
This reserved allocation slot is a closed compiler-reserved exception, not an
extensible class of implicit capabilities. Built-in owning allocation needs one
active storage provider, and the compiler must track that provider's provenance
for region escape and `@no_alloc` checks. Ordinary capabilities still require a
named `using` clause. A function that needs two allocators or requires a
particular allocator identity accepts an explicit `Alloc` value under a
non-reserved parameter or capability name. No user or future library capability
acquires reserved-slot behavior by analogy; another exception requires a
language revision with its own source-visibility and provenance argument.

Compiler interface metadata and source-mapped diagnostics must expose both
whether a function may allocate and whether returned components may remain tied
to the active provider. Human API documentation may project the same facts once
documentation tooling is implemented. The source syntax stays concise by
deliberate choice, but allocation cost and escape provenance may not be hidden
from compiler validation or review artifacts.

Owning values remember the allocator provenance of storage they contain. A
public function's effect summary records whether each returned owning component
may contain storage from the active `alloc` provider. Calling that function
under `region scratch` therefore produces a result tied to `scratch`, even
though no lifetime or allocator parameter appears in source. The escape checker
propagates this hidden provenance through structs, enums, containers, boxes,
closures, and shared owners. A value becomes independent only by constructing
or cloning it under a provider whose lifetime is sufficient; changing a binding
or return annotation never promotes storage.

```text
fn build() -> Node:
    Node.new()

region scratch:
    let node = build()
    inspect(node)
```

`@no_alloc` is a verified effect contract, not a lint preference. It forbids
all heap or region allocation in the function and in checked transitive callees,
including container growth, boxing, formatted strings, escaping `Closure`
environments, and runtime-allocated async storage. Inline opaque task frames do
not count as allocation. Unknown foreign calls are
rejected in such a scope. An `@assume_no_alloc` foreign declaration marks an unsafe promise; calls
still require an `unsafe` boundary and it is not a verified guarantee.

```text
@no_alloc
fn dot(a: Span[F32], b: Span[F32]) -> F32:
    var sum = 0.0
    for i in 0..a.len:
        sum += a[i] * b[i]
    sum
```

The compiler emits an effect summary for every public function. Tooling can
therefore distinguish `verified no allocation`, `may allocate`, and `assumed
foreign contract`, and can show which result components may carry active-
allocator provenance rather than guessing from source spelling.

Calling a statically known async function produces an opaque, concrete task
frame whose storage can remain inline in the caller or parent async frame.
Ordinary `await` and `async let` therefore do not semantically require heap
allocation. `TaskGroup.spawn` may allocate child storage and bookkeeping through
the active allocator; it is rejected in `@no_alloc` code. A future bounded task
group may provide a separately proved allocation-free form, but v0 does not
make allocation freedom depend on optimizer success.

### Allocation failure

Ordinary allocating constructors such as `String.new`, `List.with_capacity`,
`Box.new`, and `Shared.new` are infallible APIs: allocation failure traps and
the process aborts according to the selected runtime policy. They never return
null, silently retry, or introduce an undeclared error path.

Code that must recover from resource exhaustion uses the corresponding
`try_*` operation, which returns `T!AllocError` and uses the active `Alloc`:

```text
fn cache_entry(data: Span[Byte]) -> Box[Entry]!AllocError:
    Ok(Box.try_new(Entry.from(data))?)
```

The standard library provides fallible capacity-growth and construction forms
for every owning container. A region exhaustion is the same `AllocError` on a
fallible call and an abort on an infallible call. `@no_alloc` rejects both
forms; it is a proof that neither allocation nor allocation failure occurs.

### Owned indirection: `Box[T]`

`Box[T]` is the standard single-owner indirection type. `Box.new(value)`
allocates through the active `alloc` capability and owns both the allocation
and its contained `T`; dropping the box drops `T` and releases that individual
allocation when its allocator supports deallocation. It is the ordinary tool
for recursive data, stable-address objects, and explicitly heap-allocated
values—not a second ownership model.

```text
enum Tree:
    Leaf(value: I64)
    Branch(left: Box[Tree], right: Box[Tree])

let node = Box.new(Tree.Leaf(42))
let value: borrow Tree = node[]
let tree: Tree = consume(node).into_inner()  # consumes the Box
```

`Box[T]` is always affine, regardless of whether `T` is `Copy`: the box is the
sole owner of its allocation and must never be implicitly duplicated. The
empty postfix `[]` is its only
language-level dereference form: in a read context `box[]` is a shared borrow
of `T`; a mutable-place context may produce an exclusive borrow only from a
mutable `Box` place. Dereference never transfers the element;
`consume(box).into_inner()` makes that transfer explicit. `Shared`, `Weak`,
`RawPtr`, and `dyn` use explicit library or unsafe-pointer operations instead
of `[]`. A `Box` allocated in a region remains region-bound and therefore
cannot escape that region.

### Explicit shared ownership: `Shared[T]` and `Weak[T]`

`Shared[T]` is Kero's opt-in atomic reference-counted owner. It is not an
implicit fallback for affine ownership: creating it allocates through the
active `Alloc`, and cloning it explicitly increments a count. It is useful when
one immutable value must outlive and be owned by several independently scoped
tasks or objects.

```text
let config = Shared.new(load_config()?)
let worker_config = config.clone()
let node = Shared.new(Node.root())
let parent: Weak[Node] = node.downgrade()

match parent.upgrade():
    Some(owner) => inspect(owner)
    None => ()
```

`Shared` supplies shared access only; mutable shared state requires `Mutex` or
an atomic type. `Shared[T]` is `Send` and `Sync` only when `T` is both `Send`
and `Sync`: atomic ownership accounting does not make the contained data safe.
`Weak[T]` does not keep `T` alive and `upgrade()` returns `Shared[T]?`, which
breaks ownership cycles explicitly. `Shared` requires a target atomic pointer
capability and is unavailable where that capability is absent; Kero never
silently substitutes non-atomic reference counting. Region-allocated `Shared`
and `Weak` values obey the usual non-escape rule.

## Regions

`region` creates a lexical bump allocator, makes it the active `alloc`,
and releases its storage in bulk at block exit.

```text
let heap = Alloc.system()
region scratch:
    let ast = parse(source)
    let ir = lower(ast)
    optimize(ir)
# live values are dropped, then scratch storage is released in bulk
```

Regions are allocation regions, not destructor-elision regions. On ordinary
block exit Kero first completes any nested structured async epilogue, then runs
live values' `Drop` implementations in reverse initialization order, and only
then releases the region's storage. A region allocator's individual
deallocation operation is a no-op. This preserves RAII for files, locks, GPU
handles, and values that own storage outside the region.

An optimization that skips drops is permitted only when the compiler proves
that every reachable value is `TrivialDrop`; it is not a user-visible v0 mode.

Region ownership never escapes its block:

1. a region-allocated value cannot be returned or stored outside the block;
2. a borrow of region storage cannot outlive the block;
3. region ownership cannot be sent through a channel or to a detached task.

A scoped child task may temporarily capture an immutable borrow of parent or
region data. The borrow remains reserved until that child is joined. It may not
capture a mutable borrow, and it may not send the borrow onward. See
[Concurrency](concurrency.md) for the task rules.

```text
region scratch:
    let message = build_message()
    async with TaskGroup[ProcessError]() as group:
        group.spawn(fn[borrow message]() async -> ()!ProcessError:
            inspect(message)
            Ok(())
        )
        await group.join()?

    with alloc = heap:
        let owned = message.clone()      # owns heap storage, not scratch storage
        await sender.send(consume(owned))?  # ownership transfer
```

Allocation provenance is part of the value's hidden region relationship.
Merely calling `clone` does not promote a value: it uses the active allocator.
To send a clone beyond a region, source must explicitly install an allocator
whose storage outlives the send, as above, and the cloned value must contain no
borrow of the region.

## Views, pointers, and aliases

`Span[T]` is a borrowed view. A `mut Span[T]` is exclusive access to the
elements it denotes, not merely exclusive access to the span header. Safe code
therefore cannot pass overlapping shared and mutable spans to the same call.
This gives optimizers a sound no-alias fact for ordinary numeric loops.

The standard library exposes structural ways to prove disjointness. For
example, `split_at_mut` consumes one mutable view for the duration of the call
and returns two non-overlapping mutable views. This is the safe building block
for independent vector loops and scoped parallel work.

```text
let (left, right) = samples.split_at_mut(mid)?
process_left(left)
process_right(right)
```

Only compiler-known view operations may manufacture multiple mutable views
from one. User APIs cannot assert disjointness without `unsafe`.

Kero's memory-safety guarantee applies to compiler-checked safe code and to
foreign/unsafe adapters whose contracts have been audited and whose wrappers
re-establish Kero invariants. It is not a claim that arbitrary C, Mojo,
Python, or raw-pointer code becomes safe merely because a caller is safe.

`RawPtr[T]` is non-null by default. Nullable pointers use `RawPtr[T]?`.
Pointer arithmetic, conversion from raw storage, and unverified foreign
contracts require `unsafe:`. An unsafe block does not disable the borrow checker
or create a second set of ordinary-reference semantics. It permits only
operations whose local proof obligation the compiler cannot discharge: raw
pointer dereference/arithmetic, foreign calls, unsafe protocol conformance, and
explicit layout/provenance assertions. Safe references, moves, initialization,
and types remain checked inside the block.

Unsafe obligations can outlive the block—for example, a raw pointer must not be
retained past its allocation—so leaving `unsafe` does not automatically restore
an invariant. A safe wrapper must validate inputs, constrain outputs, and ensure
that every reachable safe value again satisfies Kero's alias, lifetime, and
initialization rules. Tooling lists the specific obligation introduced by each
unsafe operation.

`RawPtr.read_volatile()` and `RawPtr.write_volatile(value)` are explicit unsafe
operations for MMIO and device registers. They preserve volatile access, not
atomicity or synchronization; ordinary shared-memory coordination uses the
atomic types and memory orders in [Concurrency](concurrency.md#atomics-and-memory-order).

### Bounds and indexing

Built-in `List[T]`, `Span[T]`, and `[T; N]` indexing is bounds-checked in safe
host code. An out-of-bounds indexing operation traps with the caller's source
location; `get` is the non-trapping alternative and returns `T?` or
`borrow T?` as appropriate. Negative indices have no Python-style meaning: a
negative literal used to index a built-in collection is a compile error, and a
negative runtime signed index fails the ordinary bounds check.

```text
let first = values[0]              # traps if values is empty
let last = values.get(values.len - 1)
# values[-1]                       # compile error
```

The future kernel domain may provide an explicitly unchecked access operation
only inside a kernel contract that is either explicitly unsafe or carries a
compiler-checked launch/bounds proof. Failure to prove the contract is a
compile-time error; an optimization profile may not turn the operation into
unchecked behavior. Ordinary `[]` never silently changes from checked host
indexing to unchecked device indexing.

### Safety profiles and optimization

Safe Kero has one memory-safety meaning in debug, release, CPU, and accelerator
profiles. A backend may remove a bounds check only after proving the access
safe; selecting an optimization profile may not turn a safe operation into
unchecked or undefined behavior. Target-specific kernels may use an explicitly
unchecked operation only when their launch contract and unsafe boundary say so.

An optional hardened or instrumented profile may add bounds, provenance, or
foreign-call checks for testing and diagnostics. Those checks are additive and
must not change the source or ABI contract. Conversely, an unsafe operation or
foreign assumption remains unsafe even when instrumentation happens to catch a
particular failure; runtime detection is not a static proof.

## Failure and destruction

Recoverable errors are ordinary returns. `?`, `return Err(...)`, and
cancellation-aware APIs use normal scope exit. A structured async epilogue joins
children first when present; `defer`, `errdefer`, and `Drop` then run
synchronously. Traps abort and make no cleanup guarantee.

Use-after-move is always a compile-time error in safe Kero. It is not a
recoverable runtime trap.

## String and collection ownership

`Byte` is a prelude alias for `U8`. `String` owns validated UTF-8 storage,
`Str` is a borrowed validated view, `Rune` is one Unicode scalar value, and
`Span[Byte]` is a borrowed raw-byte view. `String` automatically borrows to
`Str`. `List[T]` is an owning growable collection; `[T; N]` is a fixed-size
inline array. `Box[T]` is the owning indirection type
described above. `Shared[T]` and `Weak[T]` are the explicit shared-ownership
types.

```text
fn List[T].get(self, index: Int) -> borrow T?:
    ...

fn List[T].pop(self: mut) -> T?:
    ...
```

`get` is a view operation; `pop` transfers ownership. This distinction keeps
generic containers correct for move-only elements.

Owning collection mutators consume inserted values: `List.push(value: owned
T)`, `Map.insert(key: owned K, value: owned V)`, and indexing assignment all
transfer ownership on success. A fallible API declares what happens to each
owned input on failure. Retry-oriented mutators such as `try_push` and
`try_insert` return uncommitted values inside their error; constructors such as
`Box.try_new(value)` may consume and deterministically drop `value` on allocation
failure. No path leaks a destructor obligation or leaves ownership ambiguous.

`Map.insert(key: owned K, value: owned V) -> V?` returns ownership of a replaced
value, and `Map.remove(key) -> V?` returns ownership of a removed value. Ignoring
either optional result explicitly drops the old value at the statement
boundary; replacement never leaks or silently aliases it.
