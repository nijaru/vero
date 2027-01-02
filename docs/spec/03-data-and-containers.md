# 3. Data and Containers

## Nominal and structural data

An ordinary `struct` or `enum` requires independent fields or payloads.
A `view struct` or `view enum` admits scoped dependencies. Matching a
dependent enum preserves dependencies of the surviving payload; destruction
visits only initialized parts of the active case. An `enum` has a
finite set of cases, each with no payload, a positional payload, or a
named payload. Tuples are structural products with positional fields.
A `type` alias names an existing type without creating a distinct type.

Construction and patterns follow the declaration. For a unit case declared
`End`, write `.End`, never `.End()`. This also applies to `None`. A positional
case declared `Ready()` instead has a zero-argument constructor: write
`.Ready()` to build or match the value. The bare constructor is a
[callable](06-callables-and-erasure.md).

```vero
struct Point {
    x: f32,
    y: f32,
}

view struct Words {
    first: Str,
    rest: Str,
}

view enum Token {
    Word(Str),
    Number(int),
    End,
}

enum Search[T] {
    Missing,
    Found(T),
}

type Tile = Array[Point, 64]
```

`Array[T, N]` stores exactly `N` elements inline. `N` is a nonnegative
compile-time count and the layout must fit the target. Indexing an
array, span, or list checks bounds before accessing the element. A
statically proved bound can eliminate the check.

An array literal `[e0, e1, ...]` of expected type `Array[T, N]`
checks each element against `T` and requires exactly `N` elements.
Without an expected type, the element count determines `N`. Infer a common
`T` as for [branch results](04-control-and-errors.md#matching-patterns-and-early-exits):
an independently typed element can supply context for an earlier unit
case or unsuffixed number, including through `Some`. Use numeric defaults
only if no element supplies a type.

For example, `[None, Some(7)]` and `[Some(7), None]` both have type
`Array[int?, 2]`. In `[Some(0), Some(7u8)]`, the second element makes
the first payload a `u8`. Neither `[]` nor `[None, None]` determines an
element type on its own.

For tuple elements, infer each position separately. In
`[(None, 0u8), (Some(7u8), 2)]`, the second tuple supplies the first
field’s type and the first tuple supplies the second field’s type.
Either order gives `Array[(u8?, u8), 2]`. All tuples must have the
same number of fields.

For result elements, combine the `Ok` payloads separately from the
`Err` payloads, as for branch results. In `[Ok(7u8), Err(2), Ok(0)]`,
the last zero takes type `u8`, and the error code defaults to `int`.
The array has type `Array[Result[u8, int], 3]`.

Apply the same rule recursively to nested array literals. A row of
contextual cases or unsuffixed numbers can take its type from another
row before numeric defaults apply. For example, `[[None], [Some(0)],
[Some(7u8)]]` has type `Array[Array[u8?, 1], 3]` in any row order.
Rows must have the same length, and every value must fit the inferred type.

Elements are evaluated and acquired left to right under ordinary owning
rules, copying `Copy` values and consuming non-`Copy` owners. A repeat
literal `[val; N]` uses a nonnegative compile-time count and requires
`T: Copy` when `N > 1`.
It evaluates `val` once, copies it for repetition, and discards the
acquired value for `N == 0`.

## Independent storage

`Storable` means every value of the type can be retained independently
of scoped backing and task registrars. The compiler verifies this marker;
it cannot be implemented, derived or erased as `dyn Storable`. It implies
neither copying nor thread safety. `Transfer` implies `Storable`; `Copy`,
`Send` and `Share` alone do not.

An ordinary struct or enum guarantees independent storage. Adding a
dependent field or case breaks the declaration. A `view struct` or
`view enum` permits dependencies. Like arrays, tuples, `Option` and
`Result`, it is `Storable` exactly when all its fields or payloads are
`Storable` after substitution. This includes private fields and every
case, not just the active one. Unused type arguments don't count.

For example, `view struct Slot[T] { item: T }` lets one adapter hold
either `Text` or `Str`. `Slot[Text]` is independent;
`Slot[Str]` still needs the original bytes. An ordinary `struct Slot[T]` would instead require
`T: Storable` at every use.

Spans, `Str`, scoped guards, arena loans, task handles, TCP directions
and device views have dependencies of their own. Wrapping them doesn't
remove those dependencies. Use `Text` for independently retained text.

List and deque elements, map keys and map values must be `Storable` or `Copy`.
Copying a view copies its dependency, not its backing. For example,
`List[Str]` owns its element storage but borrows the text. Its type is
not `Storable`, even when the list is empty. A map is a view if either
its key or its value is a view. Such a map is neither `Storable` nor
`Send`. Set elements, boxes, shared owners and channel payloads still
require `Storable`.

Inserting or replacing an element adds its backing to the collection's
dependencies. A copied or removed value can keep that backing after the
collection is dropped. A span into a list also needs the list's storage.
A map tracks key and value backing separately, not by individual entry.
A lookup result inherits value backing, not the query or the resident key.
If an update copies a key into a value, the key's backing also becomes
value backing. The checker does not distinguish dynamic indices.

An escaping closure must have an independent
environment under the [capture rules](06-callables-and-erasure.md#closures-and-captures).
See [generic requirements](05-generics-and-traits.md#check-once-generics-inference-and-defaults).

## Ordinary containers and views

- `List[T]` owns contiguous, growable storage. A span borrows initialized
  elements. `view [T]` permits reads and `view mut [T]` permits in-place
  mutation. During an element or view loan, conflicting element access
  and operations that invalidate storage are forbidden.
  Arrays and lists support [range parameters and views](02-ownership-and-borrowing.md#range-parameters-and-views).
  `xs.split_at(i)` lends two shared views. `mut xs.split_at(i)` lends
  two disjoint exclusive views. Both check the cut.
- `Map[K, V]` and `Set[T]` own their entries. Lookup borrows its query
  for hashing and equality. A `Map[Text, V]` or `Set[Text]` can look up a
  `Str` directly without constructing a `Text`. Insertion takes the key
  and value for a map, or the element for a set. A map’s `inspect(key)`
  lends the existing value for reading and `entry(key)` lends it for
  mutation. Both skip the body on a miss. Structural changes to the map
  wait until the projection ends. Maps visit entries in insertion order.
  Updating an existing key preserves its position. Removing and inserting
  it again puts it last. [`set`](../stdlib/map.md#stdmap) copies a
  borrowed text key only on a miss.
- `Box[T]` owns one heap allocation. An interface can lend the boxed
  value through a dependent view or a yielding accessor, or transfer
  it out by consuming the box. `Box[dyn Trait]` owns an erased value
  and invokes the trait through dynamic dispatch.
- `Str` views validated UTF-8. A text view carries the dependency of the
  viewed bytes. Slicing checks the requested byte range and character
  boundaries unless those checks are already proved.

Wrapping a view in an option, result, or tuple does not make it
`Storable`. The [collection rule](#independent-storage) preserves
the dependency rather than turning a borrow into independent storage.

Use [bulk conversion](../stdlib/collections.md#building-collections) for
prepared data. When later work depends on successful insertion, use
separate statements with `?` or `catch`. The partial collection is an
ordinary local: a handler in its scope can still use it.

## Scoped `Arena`

An `Arena` is a scoped bump allocator. Its allocation methods take
shared `self` and update internal bump metadata without an exclusive
whole-arena loan. Each successful allocation produces fresh storage
and leaves earlier allocations valid, so multiple `ArenaVal[T]` owners
from the same arena can be live together.

- `Arena.new(capacity)?` reserves a fixed byte budget. Negative capacity
  traps; failure to reserve the region returns `AllocationError.Refused`.
- `arena.alloc(take v)` returns `ArenaVal[T] ! AllocationError from self`.
  If the aligned payload does not fit, it drops the input and reports
  refusal without advancing the cursor.
- `arena.alloc_recover(take v)` returns the original input with the
  error instead. Only the successful owner depends on the arena.

`ArenaVal[T]` is an affine owner with a dependency on the arena.
The payload must be `Storable`; the wrapper itself is not. A view into
the payload also depends on the owner’s storage. `arena.reset()` takes
`mut self` with exclusive access
to the entire arena. Reset and arena destruction require all surviving
owner and view loans and outstanding operations using the region to finish.

`ArenaVal[T]` is trivially destructible when `T` and all its contents
need no destruction. When the checker can prove this, the arena loan
ends at last use, including any use through a derived view or a deferred
expression. The wrapper remains affine. If `T` needs destruction, its sole
destruction obligation travels with the owner. Custom `Drop` and
structural field cleanup run exactly once when the owner reaches its
lexical cleanup or is explicitly destroyed with `drop(take x)`. The
loan stays live through that cleanup.

Reset and arena destruction reclaim region memory in O(1) without
visiting allocations. Total teardown adds the cost of any required
payload destruction.

## `Pool[T]` and `Id[T]`

A pool owns a densely stored set of values with stable handles.
A compact 32-bit `Id[T]` is a copyable, typed token. Graph nodes, ASTs,
ECS components, and parent links can store these tokens as ordinary
values. Reading a token itself requires no access to the pool.

The token carries the pool identity, the slot, and its generation, in
an implementation-defined encoding. A lookup validates the exact pool
identity and slot generation and checks that the slot is occupied.
A token from another pool or a removed entry fails lookup. Redeeming a
valid token borrows or yields access under the same rules as other
container access. `inspect` yields the stored read place for any element
type, and `entry` yields the exclusive place. Both skip their body on
an invalid token. `get` returns `PoolView[T]? from self` with visible
field projections. A pool can move values in storage without changing
their IDs. Removing a value invalidates its token before the slot can
be reused. See the [pool API](../stdlib/memory.md#pool).

The 32-bit token space is finite. A pool must retire a slot before its
generation would repeat. Dropping a pool can release its identity for
reuse, but no token issued under a previous assignment of that identity
may name a new entry. Lookup must remain safe even if a stale ID outlives
its pool. `insert` reports `PoolError.Exhausted` for a depleted token
budget and `PoolError.Allocation` for storage refusal. It drops the rejected
item; `insert_recover` returns it with the error instead.
An `Id[T]` grants neither a loan nor thread-safety by itself.

## Struct-of-arrays `Table[T]`

A `Table[T]` owns a row count and one contiguous, aligned column for
each field of `T`. An eligible `T` is a nominal struct without custom
row `Drop`. Its fields may be affine and may have their own `Drop`.
The table takes ownership of the fields on insertion and destroys a
disposed row's fields in reverse declaration order. Column projections
on the table and its range views use the row field's name and visibility
for reads and writes. All columns use the same row indices. The table
and its views maintain a single row count. Row insertion and removal
update the columns together. `swap_remove` transfers
out the selected row and fills its slot with the last row if distinct.
The table destroys remaining rows in reverse current index order.

Growth preflights and reserves the required capacity across all
columns before moving any fields, including fields of existing rows.
If any column reservation fails, the table releases staged storage and
keeps every original column. The [insertion rules](#allocation-guarantees)
determine who owns the rejected row.

```vero
struct Particle {
    x: f32,
    vx: f32,
}

fn advance(mut p: MutTableSpan[Particle], dt: f32) {
    for i in 0..p.len() {
        p.x[i] += p.vx[i] * dt
    }
}

fn example() -> ! AllocationError {
    var particles = Table.[Particle].new()
    particles.push(Particle { x: 0.0, vx: 2.0 })?
    var rows = mut particles.span()
    advance(mut rows, 0.5)
}
```

`p.span()` returns a `TableSpan[T]` for reading and `mut p.span()`
returns an exclusive `MutTableSpan[T]`. Field projections such as
`p.x` and `p.vx` lend the corresponding columns within the selected
range and carry table loans. Distinct columns are known disjoint.
Use `p.split_at(i)` for shared row views or `mut p.split_at(i)` for
disjoint exclusive halves. See the [table API](../stdlib/collections.md#table).
An operation that invalidates a column loan, such as a `push` that
can grow the table, is blocked for the lifetime of the column view. Reading
a `Copy` scalar with `let v = p.x[i]` leaves no continuing loan.
Use columns and indices, such as `for i in 0..p.len()`, to traverse
the data. A logical row spans separate columns and cannot be lent as a
single `mut Row` place.

Unit-stride columns and known disjointness let CPU code auto-vectorize
and accelerator lanes access consecutive rows with coalesced loads
and stores. The type supplies the layout without hand-maintained
parallel arrays. Vectorization and coalescing still depend on the
traversal's accesses and the target.

## Allocation and storage

Hosted collections use the process allocator. Moving a collection,
passing it to a helper or sending it to another worker does not rebind
its storage. A container owns its own buffer; moving an existing owner
into it does not move that owner's allocations into the buffer.
For example, reserving space in a `List[Text]` reserves slots for text
values, not the bytes those values own.

Use caller-provided arrays and spans for fixed storage. A scoped
[`Arena`](#scoped-arena) owns its chunks; it does not redirect allocations
made by its payloads.

Use `try_clone()?` to duplicate a list or a concrete box. Neither owner
implements infallible `Clone`. If allocation or an element clone fails,
the operation destroys any partial copy and leaves the source valid.
[`CloneError`](../stdlib/core.md#core-traits) distinguishes storage refusal
from the element’s own error. A list reserves before cloning in index
order; a box clones the payload before allocating its new storage.

### Allocation guarantees

A recovery primitive reports refusal without allocating an error.
[`Box.new(take v)?`](../stdlib/memory.md#box) drops the input on refusal;
`Box.new_recover(take v)` returns it with the error.
List and table `push`, deque `push_front` and `push_back`, and list
`insert` consume the supplied item on both paths. On allocation refusal
the collection keeps its length, capacity and contents. The rejected
item is destroyed before the caller handles the error. The corresponding
push methods ending in `_recover` instead return `(AllocationError, T)`
with that exact item. List rules include `Bytes`. An invalid insertion
index traps before growth.

`filled`, `resize`, `extend` and `append` report capacity overflow or allocation
refusal as `AllocationError.Refused`. Negative sizes trap. Refusal preserves
the length, capacity and contents of every input list. `extend` copies
from a borrowed span of copyable elements. `append` moves from a second
exclusively borrowed list, emptying it only on success. Neither needs to
return an owner in its error. `extend_reserved` copies without growth;
exceeding spare capacity traps before the first copy.

For `List`, `Bytes`, `Map`, `Set`, `Deque`, `Table`, `Pool` and `TextBuilder`,
`new()` creates an empty owner without allocating backing storage.
`with_capacity(n)` requests room for at least `n` items in a new owner;
`reserve(n)` requests room for at least `n` more in an existing owner.
Both return `AllocationError.Refused` on size overflow or allocation
refusal. Negative counts trap. Refusal leaves an existing owner unchanged.

Map and set insertion replaces equal entries without growing. On refusal,
`insert` destroys the incoming owners and reports `AllocationError.Refused`.
`insert_recover` returns them instead. Neither changes the collection on
refusal. Set union, intersection and difference borrow their inputs and
release any partial output on refusal.

For example, if `map.insert_recover` refuses a populated list, the error
owns the key and the entire list. If a later `push_recover` into a resident list refuses an
item, the list stays in the map and only the item comes back with the
error. Neither guarantee covers allocation in argument expressions,
callbacks or a retry.

## Single-threaded shared ownership and interior mutability

`Shared[T]` and `Weak[T]` are affine worker-local handles with neither
`Send` nor `Share`. `.share()` explicitly acquires another counted
handle. A weak handle does not keep the payload alive. Upgrading a
weak handle returns a strong handle only if the payload is alive.
The last strong drop destroys the payload. A strong handle's
`inspect` yields a shared read place even with exclusive access to the
handle. Keep the strong handle alive for every read derived from it.

`Arc[T]` uses atomic reference counts across threads. `Mutex[T]`
provides synchronized exclusive access and `Atomic[T]` provides
explicit atomic operations. Shared owners cannot hide dependent views.
The [execution contracts](08-concurrency-and-compute.md) cover thread
access, transfer, and completion. See the [shared ownership API](../stdlib/sync.md#shared-ownership)
for construction, weak handles, and payload access.
