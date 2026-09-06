# Memory

This document is normative for the single-threaded **general-program-v0**
source profile. Later allocation, shared-ownership, concurrency, and FFI
profiles must not change the rules stated here for ordinary owned values and
borrows.

## Model

Kero is an affine, ownership-based language with deterministic destruction.
General-program v0 uses one runtime-backed allocation policy. Safe code has no
tracing GC, no implicit reference counting, and no runtime use-after-move
checks.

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

Moves apply to whole places only. A projection — `record.field`, a tuple
element, or an indexing expression — cannot be consumed or otherwise moved out
in general-program-v0: `consume(record.field)` is rejected, and an owned use of
a projected non-`Copy` place is rejected with it. Read a projected value by
borrow, replace it by assignment to the projection, or move the whole aggregate
and read the field out of the destination. Partial destruction does not exist:
a value is dropped exactly once, whole, after its last use. Graduating partial
moves requires specifying remaining-field liveness, reassignment of moved
projections, and drop suppression for custom-`Drop` aggregates; none of that is
in v0.

```text
fn inspect(data: Buffer) { # shared borrow
    print(data.len)
}

fn clear(mut data: Buffer) { # exclusive borrow
    data.clear()
}

fn into_bytes(owned file: File) -> List[Byte]!IoError {
    file.read_all()
}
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
- leaving the lexical scope that owns a borrowed place is an absolute upper
  bound for that borrow.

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
fn first(items: Span[T]) -> borrow T? {
    items.get(0)
}

extend User {
    fn name(self) -> borrow Str {
        self.name.as_str()
    }
}

# Invalid in v0: the returned borrow could come from either argument.
# fn choose(a: Str, b: Str) -> borrow Str:
```

Stored fields own by default. User-defined stored `borrow`, `mut`, and
redundant `owned` qualifiers are rejected in v0. `Str` and `Span[T]` are
standard-library view types with compiler-known hidden lifetime relationships
and are the only stored-view exceptions. A user-defined struct may therefore
contain a `Str` or `Span[T]` field, but that exception does not make the
aggregate a general multi-input borrow-return carrier.

Any value that contains views carries the union of their provenance anchors,
including through tuples, enums, containers, boxes, and nested user-defined
aggregates. A returned value may contain views only when that
union is empty or is anchored to `self` or the single permitted borrowed input;
multiple external anchors are rejected as an ambiguous borrowed return
(`O4103`). Constructing an owning wrapper does not erase view provenance. This
prevents a `List[Str]` or record with fields from different inputs from
smuggling a multi-source borrow through an otherwise owning return type. A
cursor-tied borrowed associated result remains deferred, so callback-style
zero-copy is the current safe escape hatch while the general iterator design
is still open. Ordinary associated types are supported when their conformance
bindings can be normalized independently of a borrow origin. This keeps
ordinary APIs readable while avoiding unnameable, cross-module borrow
contracts.

Low-level libraries may eventually construct a safe view from raw storage, but
the constructor must cross an audited `unsafe` boundary that records the view's
provenance, access mode, and disjointness obligations. The initial
`split_at_mut` implementation is compiler-known; this boundary is the future
portable way for third-party libraries to build equivalent safe abstractions
without adding lifetime syntax or compiler-specific patches.

## Allocation

General-program v0 uses the runtime's selected owning allocator. Portable
source cannot replace it, create a lexical allocation region, or depend on an
allocator identity. Allocation is still source-visible through owning
constructors such as `String.from`, `List.from`, `List[T].new`, and `Box.new`,
and is explicit in the compiler effect summary and KIR.

An implementation may use stack, heap, static, or scalarized storage when that
choice preserves observable behavior. The source type describes ownership and
layout guarantees, not a particular physical placement: `[T; N]` is fixed-size
inline storage, but Kero does not promise that every local array resides on the
machine stack.

`@no_alloc` is a verified effect contract, not a lint preference. It forbids
runtime-backed allocation in the function and in checked transitive callees,
including container growth, boxing, formatted strings, and escaping closure
environments. An unknown provider call is rejected unless its adapter supplies
a compiler-known no-allocation contract. An unverified provider promise never
becomes a checked guarantee merely because it is convenient for the backend.

```text
@no_alloc
fn dot(a: Span[F32], b: Span[F32]) -> F32 {
    var sum = 0.0
    for i in 0..a.len {
        sum += a[i] * b[i]
    }
    sum
}
```

The compiler emits an allocation summary for every public function so tooling
can distinguish `verified no allocation` from `may allocate`. A backend may
remove or relocate an allocation only when the optimization preserves Kero's
ownership, failure, and destruction contracts.

### Allocation failure

Ordinary allocating constructors such as `String.from`, `List.from`,
`List.with_capacity`, and `Box.new` are infallible APIs: allocation failure
traps and the process aborts according to the selected runtime policy. They
never return null, silently retry, or introduce an undeclared error path.

Code that must recover from resource exhaustion uses the corresponding
`try_*` operation, which returns `T!AllocError`:

```text
fn cache_entry(data: Span[Byte]) -> Box[Entry]!AllocError {
    Ok(Box.try_new(Entry.from(data))?)
}
```

The standard library provides fallible capacity-growth and construction forms
for every owning container. `@no_alloc` rejects both infallible and fallible
forms; it proves that neither allocation nor allocation failure occurs.

### Owned indirection: `Box[T]`

`Box[T]` is the standard single-owner indirection type. `Box.new(value)` uses
the runtime allocator and owns both the allocation and its contained `T`;
dropping the box drops `T` and releases the allocation. It is the ordinary tool
for recursive data, stable-address objects, and explicitly allocated
values—not a second ownership model.

```text
enum Tree {
    Leaf(value: I64)
    Branch(left: Box[Tree], right: Box[Tree])
}

let node = Box.new(Tree.Leaf(42))
let view: borrow Tree = node.value
let tree: Tree = consume(node).into_inner()  # consumes the Box
```

`Box[T]` is always affine, regardless of whether `T` is `Copy`: the box is the
sole owner of its allocation and must never be implicitly duplicated. The
named `.value` accessor is its only language-level element access. In a read
context `box.value` is a shared borrow of `T`; a mutable-place context may
produce an exclusive borrow only from a mutable `Box` place. Access never
transfers the element; `consume(box).into_inner()` makes that transfer explicit.
`RawPtr[T]` uses explicit unsafe-pointer operations instead.

### Later allocation and sharing domains

User-selectable allocators, lexical allocation regions, `Shared[T]`, and
`Weak[T]` are not part of general-program v0. They remain possible later
profiles, but must reuse affine ownership, deterministic destruction,
allocation summaries, and explicit constructors. Kero never silently inserts
reference counting or chooses a source allocator based on expected type.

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
contracts require `unsafe`. An unsafe block does not disable the borrow checker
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

Recoverable errors are ordinary returns. `?` and `return Err(...)` use normal
scope exit. Unconditional `defer` actions and `Drop` then run synchronously on
the same schedule as any other normal return. Traps abort and make no cleanup
guarantee.

Use-after-move is always a compile-time error in safe Kero. It is not a
recoverable runtime trap.

## String and collection ownership

`Byte` is a prelude alias for `U8`. `String` owns validated UTF-8 storage,
`Str` is a borrowed validated view, `Rune` is one Unicode scalar value, and
`Span[Byte]` is a borrowed raw-byte view. `String` automatically borrows to
`Str`. `List[T]` is an owning growable collection; `[T; N]` is a fixed-size
inline array. Every `[a, b]` literal constructs a fixed array. Growable storage
uses `List.from(array)`, and an empty growable collection uses `List[T].new()`;
expected type never turns an array literal into a list. `Box[T]` is the owning
indirection type described above.

```text
fn List[T].get(self, index: Int) -> borrow T? {
    ...
}

fn List[T].pop(self: mut) -> T? {
    ...
}
```

`get` is a view operation; `pop` transfers ownership. This distinction keeps
generic containers correct for move-only elements.

Owning collection mutators consume inserted values: `List.push(value: owned
T)`, `Map.insert(owned key: K, owned value: V)`, and indexing assignment all
transfer ownership on success. A fallible API declares what happens to each
owned input on failure. Retry-oriented mutators such as `try_push` and
`try_insert` return uncommitted values inside their error; constructors such as
`Box.try_new(value)` may consume and deterministically drop `value` on allocation
failure. No path leaks a destructor obligation or leaves ownership ambiguous.

`Map.insert(owned key: K, owned value: V) -> V?` returns ownership of a replaced
value, and `Map.remove(key) -> V?` returns ownership of a removed value. Ignoring
either optional result explicitly drops the old value at the statement
boundary; replacement never leaks or silently aliases it.
