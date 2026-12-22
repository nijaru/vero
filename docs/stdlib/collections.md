# Collections and traversal

[Standard library](README.md) · [List](#list) · [Deque](#deque) · [Table](#table) · [Map](#map-entries) · [Set](#set-membership)

## `std.collections`

| Type | Contract |
|---|---|
| `List[T]` | Growable contiguous ownership. Length and capacity count elements. `push` adds an owner and `pop` returns the last one, if any. |
| `Deque[T]` | Growable ring buffer with ownership at both ends. |
| `Span[T]` | Shared dependent view over initialized elements. Copying the view keeps the same backing dependency. |
| `MutSpan[T]` | Exclusive dependent view over initialized elements. Moving it transfers the access. |
| `Map[K, V]` | Owns keys and values. Lookup uses `Equal` and `Hash`. Entry access yields the stored place. |
| `Set[T]` | Owns unique elements under the same equality and hashing rules. |

`std.collections` also exports [`Box[T]`](memory.md#box) and the pool types from `std.mem`.

On `Array[T, N]` and `List[T]`, these operations take constant time.

```vero
fn len(self) -> int
fn span(self) -> Span[T] from self
fn span_mut(mut self) -> MutSpan[T] from self
```

Use `buf[start..]` to read a suffix and `mut buf[start..]` to write it in
place. This works on arrays, lists and spans without copying elements.
Use [`try_slice`](../spec/07-numerics-and-text.md#slicing) when invalid bounds
should return an error instead of trapping.

```vero
fn main() {
    var buf = [10, 20, 30, 40]
    let header = buf[..2]
    assert(header[1] == 20)
    var tail = mut buf[2..]
    tail[0] = 99
    assert(buf[2] == 99)
}
```

For a whole buffer, calls at independently known span parameters can
[form these views automatically](../spec/02-ownership-and-borrowing.md#call-site-span-views),
with `mut` for exclusive access. Both forms preserve the backing
dependency and allocate no storage.

`MutSpan[T].span(self) -> Span[T] from self` lends a shared view
of the same range in constant time. Passing a mutable span directly to a
read `Span[T]` parameter makes that same shared reborrow. In either form
the loan excludes overlapping writes until the shared view's last use. `Span[T]` and `MutSpan[T]` also provide `len(self) -> int` and
`is_empty(self) -> bool`, plus `contains(self, target: T) -> bool` when
`T: Equal` (linear scan, short-circuiting on the first match, zero
allocation). `Array[T, N]` and `List[T]` expose the same `contains`
method when `T: Equal`. Length counts elements, and a span covers only
initialized elements. Both spans provide
`fn get(self, index: int) -> Option[T]` for `T: Copy` and
`accessor inspect(self, index: int) -> read T` for any `T`. On a hit, `get`
copies the element and `inspect` yields a read place. `MutSpan[T]` also
provides `accessor entry(mut self, index: int) -> mut T`, yielding an
exclusive place. When `index < 0` or `index >= len()`, `get` returns
`None` and the accessors skip their body.

`List[T]`, `Span[T]`, and `MutSpan[T]` share these queries:

```vero
fn first(self) -> T?                        # T: Copy
fn last(self) -> T?                         # T: Copy
fn binary_search(self, target: T) -> int ! int    # T: Order
```

`first` and `last` copy the corresponding element or return `None` for
an empty sequence. On input sorted in ascending order, `binary_search`
returns `Ok(index)` for a match or `Err(insertion_index)` on a miss.

Both spans provide `position(self, pred: (T) -> bool) -> int?`, which
returns the first matching index or `None`. For `T: Copy`, `MutSpan[T]`
also provides `fill(mut self, value: T) -> void` to overwrite every element
and `copy_from(mut self, src: Span[T]) -> void` to copy elements in order.
`copy_from` traps if the lengths differ.

`Span[T]` has `slice(self, range: Range[int])`
returning `Span[T] from self` and `try_slice` returning
`Span[T] ! SliceError from self`. `MutSpan[T]` provides the same methods
with `mut self` and `MutSpan[T]` results. Both follow the
[range checks below](text.md#slicing).

```vero
# Array[T, N] and Span[T]
fn split_at(self, mid: int) -> (Span[T], Span[T]) from self
# List[T] and MutSpan[T]
fn split_at(mut self, mid: int) -> (MutSpan[T], MutSpan[T]) from self
```

Both forms return disjoint views of `0..mid` and `mid..len()` in constant
time and trap unless `0 <= mid <= len()`. Either half can be empty. To
split a list for reading, use `list[..].split_at(mid)`. To write both
halves of an array, use `(mut array[..]).split_at(mid)`. Prefer `split_at`
when both halves must stay live: two separate range expressions do not
establish that their loans are disjoint. Both views keep the source dependency. The disjointness proof survives wrappers that
expose the same checked split.

### Span groups

```vero
# Span[T]
fn chunks(self, size: int) -> opaque Each[Span[T]] from self
fn windows(self, size: int) -> opaque Each[Span[T]] from self
fn simd_chunks[const N: int](self) -> (opaque Each[Simd[T, N]], Span[T]) from self

# MutSpan[T]
fn simd_chunks[const N: int](mut self) -> (opaque EachMut[Simd[T, N]], MutSpan[T]) from self
```

`chunks` visits consecutive nonoverlapping groups, including a shorter
final group if needed. `windows` visits only full groups, advancing one
element at a time. On five elements, size two gives three chunks or four
windows. Empty input gives no visits. Both trap at construction for
`size <= 0`. Construction and each step take constant time and space:
no allocation, element copy or `Copy` bound. The traversal keeps the
source loan and each visit lends a shared span for the visit only.
For fixed-width `Simd[T, N]` iteration without per-load bounds checks, see
[`simd_chunks`](compute.md#stdsimd).

### Collection capacity

`List`, `Deque`, `Map`, `Set`, `Table`, and `Pool` share the same sizing
operations. `is_empty(self) -> bool` tests whether `len()` is zero.
`clear(mut self) -> void` removes all items from a `List`, `Map`, `Set`,
`Table`, or `Pool`. `capacity()` reports the total number of live items the
collection can hold without allocating more storage. It counts entries
for maps, rows for tables, and usable slots for pools. The query takes
constant time.

- `List[int].new()` starts empty without allocating element storage.
- `List[int].with_capacity(n)?` starts empty with room for at least `n` items.
- `items.reserve(k)?` makes room for at least `k` **additional** items
  without changing the contents. Reserving within capacity does not allocate.

Neither storage request requires `Copy`. Negative counts trap. Size overflow
and allocation refusal return `AllocationError.Refused` and leave an
existing collection unchanged. Growth may relocate all items. Reserve before borrowing an
entry, element, or column, not while that borrow is live.

### List

Use `rows.push(take row)?` to append an owner. If the list cannot grow,
`push` and `insert` leave the list unchanged, drop the incoming item and
report `AllocationError.Refused`. Use `push_recover` when the caller needs
the same item back on refusal. Neither operation copies it for retry.
`pop` transfers the last element if present.

```vero
fn new() -> List[T]
fn capacity(self) -> int
fn with_capacity(capacity: int) -> List[T] ! AllocationError
fn reserve(mut self, additional: int) -> void ! AllocationError
fn push(mut self, take item: T) -> void ! AllocationError
fn push_recover(mut self, take item: T) -> void ! (AllocationError, T)
fn pop(mut self) -> Option[T]
fn insert(mut self, index: int, take value: T) -> void ! AllocationError
fn remove(mut self, index: int) -> T
fn retain(mut self, keep: (T) -> bool) -> void
fn clear(mut self) -> void
fn truncate(mut self, new_len: int) -> void
fn swap_remove(mut self, index: int) -> T
fn append(mut self, mut other: List[T]) -> void ! AllocationError
```

For `T: Copy`, a list can repeat an element or copy a span:

```vero
fn filled(n: int, value: T) -> List[T] ! AllocationError
fn resize(mut self, n: int, value: T) -> void ! AllocationError
fn extend(mut self, items: Span[T]) -> void ! AllocationError
fn extend_reserved(mut self, items: Span[T]) -> void
```

Spare slots are not accessible. `filled(n, value)`
returns `n` copies of `value`. `resize(n, value)` preserves the common
prefix, filling only new slots and retaining capacity when shrinking.
Arguments evaluate once in written order, even when no copies are needed.

Negative counts trap. On capacity overflow or allocation refusal,
`filled`, `resize`, `extend` and `append` return
`AllocationError.Refused` without changing an existing list. Constructors
allocate at most once and allocate nothing for zero elements. Reserving or
resizing within capacity does not allocate. Growth costs O(new capacity)
including relocation; without growth the cost is constant plus the work
of filling new elements. These costs treat each element as fixed size.

`extend` copies the elements of `items` to the end of the list in order.
The source stays usable and must not borrow the destination. Unlike
`append`, this operation does not move any source element. It takes
linear time in the number of copies plus relocation if the list grows.
It allocates at most once and never within capacity.

Use `out.extend(bytes)?` when the output size is unknown. If the caller
has already reserved the entire output, `out.extend_reserved(bytes)`
checks that the input fits and traps before copying if it doesn't. It
cannot grow the list. The [binary encoder](../../tests/fixtures/inventory/src/wire/lib.vro)
uses this to catch a miscount rather than silently allocating again.

`insert` shifts the suffix right and accepts indices from zero through
`len()` inclusive. `remove` returns the element at an existing index and
shifts the suffix left. Both trap on invalid indices. `retain` keeps only
elements for which `keep` returns `true`, preserving their order.

`clear` and `truncate` destroy removed elements in reverse index order
and retain capacity. `truncate` traps for a negative length and does
nothing when the requested length is at least the current length.
`swap_remove` traps on an invalid index. It returns the removed owner and
fills its slot with the last element, if different, in O(1) time.
`append` moves all elements of `other` to the end of `self` in order, leaving
`other` empty with its capacity unchanged. It takes linear time in the
number of moved elements, plus relocation of `self` if it grows. The two
lists must be distinct places and both are exclusively borrowed.
`left.append(mut right)?` prepares capacity before moving any item.
On refusal both lists are unchanged, ready for retry.

`std.collections` exports `Control`, `Each`, `EachMut`, `EachTake`,
and `Pull`. Arrays, lists, and spans implement the applicable stable
[iteration traits](../spec/05-generics-and-traits.md#scoped-iteration).
Lists, maps, and sets also implement `EachTake`. Maps and sets implement
`Each` (see [Map entries](#map-entries) and
[Set membership](#set-membership)). A stable lookup can yield a read or
mutable place via an accessor, or return `Option[View] from self`
when it produces a view. Growth or transfer that would invalidate a
loan requires that loan to end.

### Deque

```vero
fn new() -> Deque[T]
fn capacity(self) -> int
fn with_capacity(capacity: int) -> Deque[T] ! AllocationError
fn reserve(mut self, additional: int) -> void ! AllocationError
fn len(self) -> int
fn is_empty(self) -> bool
fn push_front(mut self, take item: T) -> void ! AllocationError
fn push_back(mut self, take item: T) -> void ! AllocationError
fn push_front_recover(mut self, take item: T) -> void ! (AllocationError, T)
fn push_back_recover(mut self, take item: T) -> void ! (AllocationError, T)
fn pop_front(mut self) -> Option[T]
fn pop_back(mut self) -> Option[T]
fn front(self) -> Option[T]                        # Requires T: Copy.
fn back(self) -> Option[T]                         # Requires T: Copy.
accessor inspect_front(self) -> read T
accessor inspect_back(self) -> read T
fn clear(mut self) -> void
```

Pushes transfer ownership and take amortized O(1) time; growth moves
all live elements in logical order without cloning or dropping them.
On refusal the deque stays unchanged. Ordinary pushes drop the rejected
item; the `_recover` methods return it. Pops transfer the element
from the corresponding end without allocating. `front` and `back`
copy it instead; the read accessors borrow it for the body of `if let`
and skip the body when the deque is empty. An active loan prevents
structural changes. Queries, pops, and end access take O(1) time.

`Deque[T]` implements `Each[T]`, `EachMut[T]`, and `EachTake[T]` in
front-to-back order with no intermediate collection. Taking traversal
transfers each visited item, destroys any unvisited suffix on `.Stop`,
and releases the buffer. `clear` and destruction drop live items from
back to front. `clear` keeps the buffer for reuse.

### Table

```vero
fn new() -> Table[T]
fn capacity(self) -> int
fn with_capacity(capacity: int) -> Table[T] ! AllocationError
fn reserve(mut self, additional: int) -> void ! AllocationError
fn push(mut self, take row: T) -> void ! AllocationError
fn push_recover(mut self, take row: T) -> void ! (AllocationError, T)
fn swap_remove(mut self, index: int) -> T
fn span(self) -> TableSpan[T] from self
fn span_mut(mut self) -> MutTableSpan[T] from self
fn len(self) -> int
```

A table owns one contiguous column per eligible row field. The table
and both range views count rows with `len()` and test for zero rows with
`is_empty()`. A visible
field `f: F` projects to a `Span[F]` on a shared range or lends a
`MutSpan[F]` from an exclusively accessed range, unless a shared `Span[F]`
is requested. Distinct columns and checked disjoint row splits can be
used concurrently. Shape changes require affected loans to end.

`TableSpan[T]` provides

```vero
fn split_at(self, mid: int) -> (TableSpan[T], TableSpan[T]) from self
```

`MutTableSpan[T]` provides

```vero
fn split_at(mut self, mid: int) -> (MutTableSpan[T], MutTableSpan[T]) from self
```

Both split the current range into `0..mid` and `mid..len()` in O(1),
trapping unless `0 <= mid <= len()`. The exclusive halves are disjoint.

Growth stages all required column storage before moving existing
fields or publishing a new row count. Refusal releases staged storage
and leaves the table unchanged. `push` drops the rejected row;
`push_recover` returns it. `swap_remove` traps unless `0 <= index < len()`.
It transfers row `index` to the caller, moves the last row into the vacated
index if distinct, and decrements `len` in O(1) in the number of rows.
Growth and removal transfer relocated fields without destroying them.
Destruction walks live rows in reverse current index order and destroys
still-owned fields in reverse declaration order within each row.

### Reordering

`MutSpan[T]`, `List[T]`, and `Array[T, N]` provide:

```vero
fn swap(mut self, i: int, j: int) -> void
fn reverse(mut self) -> void
fn sort(mut self, by: (T, T) -> Ordering = Order.cmp) -> ! AllocationError
fn sort_unstable(mut self, by: (T, T) -> Ordering = Order.cmp) -> void
```

`swap` exchanges two elements in constant time. It traps if either index
is out of bounds, even if the indices are equal. Equal in-bounds indices
leave the element untouched. `reverse` takes linear time. Neither operation
allocates.

Both sorts require `T: Order` only when `by` is omitted. A supplied
comparator, as in `rows.sort(by: |a, b| Order.cmp(a.name, b.name))?`,
gets two read borrows whose backing cannot escape the call.

`sort` is stable: elements that compare `.Equal` keep their relative
order. It takes O(n log n) time and O(n) scratch storage for `n` elements.
It allocates nothing for fewer than two elements and prepares scratch
before any comparison or rearrangement. On refusal it returns the error
without calling the comparator or changing the sequence. This guarantee
does not cover effects of the comparator.
`sort_unstable` may reorder equal elements. It uses no heap scratch,
at most O(log n) stack and O(n log n) worst-case comparisons.
All reordering operations exclusively borrow the receiver and relocate elements
without copying or dropping them, including affine elements.

### List and map constructors

`List.from[T: Copy](items: Span[T]) -> List[T] ! AllocationError`
copies a span or array in order. It takes linear time and leaves the
input intact on refusal. For a fixed batch of `Copy` values, prefer
`List.from([1, 2, 3])?`: it knows the length before allocating. `List.of`
can grow several times, but accepts affine elements too.

`List.of(a, b)?`, `Bytes.of(1, 2)?`, `Map.of((k1, v1), (k2, v2))?` and
`Set.of(a, b)?` consume one item or pair at a time, in argument order.
Each insertion finishes before the next argument runs. The last equal
key or set item wins, and the displaced entry is dropped.

On refusal the constructor drops the rejected item and the partial
collection, skips later arguments and returns `Err(AllocationError.Refused)`.
Earlier argument effects stand. Use separate `push_recover` or
`insert_recover` calls to keep a rejected input or a partial collection.

The argument types or expected collection type supply the element types.
You can also write `List[T].of(...)`, `Map[K, V].of(...)` or
`Set[T].of(...)`. With zero arguments and known types, `of()` always
succeeds. Prefer `new()` for an empty collection.

### Traversal search

`Range[int]` implements `Each[int]`, not `EachMut` or `EachTake`.
It generates [successive integers](../spec/07-numerics-and-text.md#ranges)
in constant space without allocating or computing the range length.
An open range can stop at the first match just like a bounded one.

`Each[Item, E]` and `Pull[Item, E]` offer two lazy adapters:

```vero
fn filter(self, pred: (Item) -> bool) -> opaque Each[Item, E] from self, pred
fn map[Out](self, f: (Item) -> Out) -> opaque Each[Out, E] from self, f

fn filter(mut self, pred: (Item) -> bool) -> opaque Pull[Item, E] from self, pred
fn map[Out](mut self, f: (Item) -> Out from value item) -> opaque Pull[Out, E] from self, f
```

Construction does not visit any items. A traversal calls `pred` once per
input and forwards only matches. `map` calls `f` once per forwarded item
and, on `Each`, lends its result for the downstream visit. On `Pull`,
`next` drops `item` before returning `Out`. The mapper can forward backing
carried by the value but cannot borrow the item slot. Adapters retain source and
callback loans. A temporary or explicitly moved source lives in the adapter
itself: `(take xs).map(f)` consumes `xs` but keeps any loans it carries.
An adapter that borrows a scoped callback cannot escape the call, even
with a `from` clause.

An `Each` chain starts a new traversal on each use. A `Pull`
chain advances the same cursor. Bind it with `var` to resume it. This
prints the first warning only if it occurs again:

```vero
import std.io.stdin

fn main() {
    var lines = stdin().lines()
    var warnings = lines.filter(|s| s.starts_with("W ")).map(|s| s.slice(2..))
    let Some(saved) = warnings.find_map(|s| Some(text(s)))? else { return }
    let first = (take saved)?
    if warnings.any(|s| s == first.str())? {
        print(first.str())?
    }
}
```

Finish using the chain before advancing `lines` directly. The mapped
slice still borrows the line buffer. On a fresh adapter chain such as
`c.filter(pred).find(test)`, the match traces to `c`, so `pred`'s
captures are released when the call returns.

For example, `xs.filter(|x| x > 0).map(|x| x * 2).fold(0, |s, x| s + x)`
sums twice the positive items. A `for` loop over the same adapters can
`break` without requesting another input. `Each` forwards `.Stop`; `Pull`
requests no further steps. Both forward producer errors unchanged. Statically dispatched chains use no heap
iterator, intermediate collection or indirect callback dispatch.

`Each[Item, E]` provides the following search helpers using a shared
receiver.

```vero
fn any(self, pred: (Item) -> bool) -> bool ! E
fn all(self, pred: (Item) -> bool) -> bool ! E
fn find(self, pred: (Item) -> bool, visit_match: (Item) -> void) -> bool ! E
fn find_map[U](self, project: (Item) -> Option[U]) -> Option[U] ! E
```

`any` stops at the first true predicate and returns false on empty input.
`all` stops at the first false predicate and returns true on empty input.
Each calls the predicate once per visited item, without collecting items.
A stream resumes after the deciding item. An error before a decision
propagates; neither method requests another item after deciding.

`Pull[Item, E]` advances the cursor and can lend the match directly:

```vero
fn any(mut self, pred: (Item) -> bool) -> bool ! E
fn all(mut self, pred: (Item) -> bool) -> bool ! E
fn find(mut self, pred: (Item) -> bool) -> Item? ! E from self
fn find_map[U](mut self, project: (Item) -> U?) -> U? ! E
fn fold[Acc](mut self, take init: Acc, step: (take Acc, Item) -> Acc) -> Acc ! E
fn try_fold[Acc, F](mut self, take init: Acc, step: (take Acc, Item) -> Result[Acc, F]) -> Result[Acc, F] ! E
```

`Each.find` calls `visit_match` on the first match within the visit and
returns whether it found one. `find_map` returns the first independent
owned projection. Neither helper allows a visit loan to escape.
On `Pull` a match stops with the cursor immediately past that
item and unread buffered input intact for a subsequent search.
Traversal failure propagates unchanged. For a fallible projection,
`Some(Err(e))` is a match: the search stops, and the caller handles
`e` separately from a read error. Neither the success nor the error
can borrow the visited line. `Pull.find`
lends the match until the next exclusive access.

For fallible `Pull`, the producer error of `any`, `all`, `find_map`, `fold`
and `try_fold` retains its dependency on `self`. The success of `fold` and
both branches of `try_fold`'s inner result inherit the backing of `init`.

For infallible `Each` traversals:

```vero
fn fold[Acc](self, take init: Acc, step: (take acc: Acc, item: Item) -> Acc from value acc) -> Acc from value init
fn try_fold[Acc, F](self, take init: Acc, step: (take acc: Acc, item: Item) -> Result[Acc, F] from value acc) -> Acc ! F from value init
```

Each step takes the previous accumulator and borrows the next item. An
empty traversal returns `init`, so the result can retain the initial
accumulator’s backing, not a loan of the traversal. A step may pass
that backing on in its result (including a step error), but cannot borrow
its own accumulator slot or the visited item.
`try_fold` stops at the first step error.
For fallible traversals, the traversal error `E` stays outermost: `fold`
returns `Result[Acc, E]` and `try_fold` returns `Result[Result[Acc, F], E]`. A step
failure is `Ok(Err(f))`, distinct from a traversal failure `Err(e)`.

### Map entries

For `Map[K, V]`, keys implement `Equal`, `Hash` and `Storable`. Values must
be `Storable` or `Copy`. Lookup borrows the query; insertion takes the key
and value.

A `Map[Text, Str]` owns its keys but borrows the bytes of its values.
`set`, `insert` and `insert_recover` retain the value’s backing, not a copy of
the bytes. A result of `get` or `remove` can outlive the map but not that
backing. A helper returning such a result declares `from value self`.
Replacing or removing one key does not release a particular backing loan.
A copy from `inspect` or `entry` keeps the value’s backing, not the slot.
This also applies when indexing an array or span of maps. Writes through `entry` survive early return and
failure. Declare the same writeback as for `set` in a helper that stores
a borrowed value. An eager entry default also contributes its backing.

```vero
fn new() -> Map[K, V]
fn capacity(self) -> int
fn with_capacity(capacity: int) -> Map[K, V] ! AllocationError
fn reserve(mut self, additional: int) -> void ! AllocationError
fn len(self) -> int
fn contains(self, key: K) -> bool
fn get(self, key: K) -> Option[V]    # Requires V: Copy.
accessor inspect(self, key: K) -> read V
fn insert(mut self, take key: K, take value: V) -> void ! AllocationError
fn insert_recover(mut self, take key: K, take value: V) -> void ! (AllocationError, K, V)
accessor entry(mut self, key: K) -> mut V
accessor always entry_or_insert(mut self, take key: K, take default: V) -> mut V ! AllocationError
accessor always entry_or_insert_with(mut self, take key: K, make: () -> V) -> mut V ! AllocationError
fn remove(mut self, key: K) -> Option[V]
fn retain(mut self, keep: (K, V) -> bool) -> void
fn keys(self) -> opaque Each[K] from self
fn values(self) -> opaque Each[V] from self
fn values_mut(mut self) -> opaque EachMut[V] from self
fn each_entry_mut(mut self, visit: (K, mut V) -> Control) -> void
```

`Map[Text, V]` also accepts borrowed `Str` keys for `get`, `contains`,
`inspect`, `entry`, `entry_or_insert`, `entry_or_insert_with`, and `remove`
without copying the key on a hit. On a miss, `entry_or_insert` and
`entry_or_insert_with` hash and probe once, then materialize an owned `Text`
key only for the new entry. `retain` keeps only entries for which `keep`
returns `true`. With the [`std.map.Key`](map.md#stdmap) bound, all seven
operations accept `K.Query` so a generic helper can use the same borrowed
query for reading, updating, inserting, and removing an entry.

`len` counts entries. `get` returns a copy of the value or `None`.
It never clones the value or borrows the map slot. For a non-`Copy`
value, use `inspect` to read it, `entry` to modify it, or `remove` to
take ownership. On a hit, `inspect` yields a read place and holds a shared loan
on the map until the body exits. `entry` yields the existing place
exclusively and structural changes wait until the accessor resumes.
Both accessors support affine and `Copy` values and skip the body on a miss.

`entry_or_insert` probes once. On a hit it keeps the resident key and
drops the incoming default and key. On a miss it inserts both. Either
way it lends the value exclusively. If growth fails, the map stays
unchanged, both inputs are dropped and the [`with` expression](../spec/02-ownership-and-borrowing.md#yielding-accessors)
returns `AllocationError.Refused` without running the body.

```vero
fn increment(mut counts: Map[int, int], key: int) -> ! AllocationError {
    with mut count = counts.entry_or_insert(key, 0) {
        count += 1
    }?
}
```

`entry_or_insert_with` calls `make()` only after securing a vacant
slot. A hit or refusal drops the incoming key without calling `make`.
Use `insert_recover` if you need rejected inputs back for retry.

On a hit, `insert` and `insert_recover` replace both owners in place,
destroying the old value and then the old key. Use `entry` to change just
the value. If growth or compaction fails on a miss, both insertion methods
leave the map unchanged. `insert` drops the incoming value and key and
reports `AllocationError.Refused`; `insert_recover` returns both for retry.

`contains` tests for a hit. `remove` destroys the stored key and returns
the stored value by ownership, or returns `None` on a miss.

`Map[K, V]` implements `Each[(K, V)]` (borrowing each live entry without
copying or moving, even when `K` or `V` is affine) and `EachTake[(K, V)]`
(consuming the map, transferring each visited pair by ownership, and
destroying any unvisited entries once on `.Stop`). `keys` and `values`
return zero-allocation scoped traversals borrowing `self`. `values_mut`
and `each_entry_mut` borrow `mut self` to mutate stored values in place
while keeping keys read-only and excluding structural changes. `Map[K, V]`
does not implement `EachMut[(K, V)]`, because mutating keys in place would
violate [resident key stability](#resident-key-stability).

### Set membership

For `Set[T]`, elements implement `Equal` and `Hash`.

```vero
fn new() -> Set[T]
fn capacity(self) -> int
fn with_capacity(capacity: int) -> Set[T] ! AllocationError
fn reserve(mut self, additional: int) -> void ! AllocationError
fn len(self) -> int
fn contains(self, item: T) -> bool
fn insert(mut self, take item: T) -> bool ! AllocationError
fn insert_recover(mut self, take item: T) -> bool ! (AllocationError, T)
fn remove(mut self, item: T) -> Option[T]
fn is_subset(self, other: Set[T]) -> bool
# T: Copy
fn union(self, other: Set[T]) -> Set[T] ! AllocationError
fn intersection(self, other: Set[T]) -> Set[T] ! AllocationError
fn difference(self, other: Set[T]) -> Set[T] ! AllocationError
```

`Set[Text]` accepts borrowed `Str` arguments for `contains` and `remove`
without copying the key. `is_subset` tests whether every element of `self`
is in `other`. `union`, `intersection`, and `difference` return new sets
containing elements in either set, in both, or in `self` only, respectively.
On refusal they drop the partial result and leave both inputs unchanged.

`len` counts elements. `contains` tests for an equal element.
Insertion returns `true` for a new element. On an equal hit it replaces
and destroys the displaced element and returns `false`. On allocation
refusal, both methods preserve the set. `insert` drops the new element;
`insert_recover` returns it. `remove` returns the stored element by ownership or
`None` on a miss. `Set[T]` implements `Each[T]` (borrowing each live
element) and `EachTake[T]` (consuming the set and destroying unvisited
elements on `.Stop`). `Set[T]` does not implement `EachMut[T]`.

For both maps and sets, `capacity()` counts live entries, not raw hash
slots. Removal can reduce this guarantee because a deleted slot may not
be reusable by the next key. Insertion or reservation can rebuild the
table at the same size to clear deleted slots. Rebuilding moves entries
using stored hashes without calling user `Hash` or `Equal` methods.

### Resident key stability

A key's `Equal` and `Hash` results must stay invariant while it resides in
a `Map` or `Set`, where the set element is the key. For example, comparison
and hashing must exclude mutable interior state reached through an
`Atomic` or `Mutex`. Violating this requirement can cause logical lookup
or uniqueness errors, including missing keys or duplicate entries.
Memory safety is preserved.

Maps traverse live entries in insertion order, including through `keys`,
`values`, mutable visits and consuming loops. Replacement keeps the
position; removal followed by insertion appends. Growth and compaction
preserve order. The native hash table stores two links per slot to
traverse live entries without sorting or allocating a second collection.
Set iteration order is unspecified.

### Allocation and refusal

A failed `reserve` leaves the collection unchanged. When a call takes
an owner, check what its error carries. `List.push` drops a rejected item;
`List.push_recover`, `Box.new_recover` and `Map.insert_recover` return unaccepted
owners in the error. Completed effects from preparing arguments stand.

[Hosted collections](../spec/03-data-and-containers.md#allocation-and-storage)
use the process allocator. A collection's capacity describes its own
storage, not allocations by elements or callbacks. For example,
`rows.push(text(s)?)?` propagates two independent failures: copying
`s` into owned text, then growing the list.

### Concurrency markers

- `Text` is `Send` and `Share` on hosted targets, where its immutable
  shared buffer uses thread-safe reference counting.
- `List[T]`, `Deque[T]`, `Map[K, V]`, `Set[T]`, `Option[T]`, `Result[T, E]`,
  `Table[T]`, `Pool[T]`, and `Box[T]` are `Send` when their owned
  type arguments are `Send`, using the hosted default cross-worker
  allocator where applicable. They are `Share` when those types are `Share`.
- `Box[dyn Trait + M]` is `Send` exactly when `M` includes `Send`, and
  `Share` exactly when it includes `Share`.
- When `T: Send`, `Sender[T]` is `Send` and `Share`, and `Receiver[T]`
  is `Send` only.
- `Arena` and `ArenaVal[T]` are neither `Send` nor `Share`.
