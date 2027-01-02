# Collections and traversal

[Standard library](README.md) · [List](#list) · [Deque](#deque) · [Table](#table) · [Map](#map-entries) · [Set](#set-membership)

## `std.collections`

| Type | Contract |
|---|---|
| `List[T]` | Growable contiguous ownership. Length and capacity count elements. `push` adds an owner and `pop` returns the last one, if any. |
| `Deque[T]` | Growable ring buffer with ownership at both ends. |
| `view [T]` | Shared dependent view over initialized elements. Copying the view keeps the same backing dependency. |
| `view mut [T]` | Exclusive dependent view over initialized elements. Moving it transfers the access. |
| `Map[K, V]` | Owns keys and values. Lookup uses `Equal` and `Hash`. Entry access yields the stored place. |
| `Set[T]` | Owns unique elements under the same equality and hashing rules. |

`std.collections` also exports [`Box[T]`](memory.md#box) and the pool types from `std.mem`.

On arrays, lists and spans, `buf[..]` lends a shared view of all elements.
Use `mut buf[..]` for an exclusive view of writable storage.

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

A whole array or list passed to `buf: [T]` or `mut buf: [T]` can
[form these views automatically](../spec/02-ownership-and-borrowing.md#range-parameters-and-views),
with `mut` for exclusive access. Both forms preserve the backing
dependency and allocate no storage.

On a `view mut [T]`, `buf[..]` reborrows the same range for reading. Passing an exclusive view directly to a
read `[T]` parameter makes that same shared reborrow. In either form
the loan excludes overlapping writes until the shared view's last use. `view [T]` and `view mut [T]` also provide `len(self) -> int` and
`is_empty(self) -> bool`, plus `contains(self, target: T) -> bool` when
`T: Equal` (linear scan, short-circuiting on the first match, zero
allocation). `Array[T, N]` and `List[T]` expose the same `contains`
method when `T: Equal`. Length counts elements, and a span covers only
initialized elements. Both spans provide
`fn get(self, index: int) -> Option[T]` for `T: Copy` and
`accessor inspect(self, index: int) -> read T` for any `T`. On a hit, `get`
copies the element and `inspect` yields a read place. `view mut [T]` also
provides `accessor entry(mut self, index: int) -> mut T`, yielding an
exclusive place. When `index < 0` or `index >= len()`, `get` returns
`None` and the accessors skip their body.

`List[T]`, `view [T]`, and `view mut [T]` share these queries:

```vero
fn first(self) -> T?                        # T: Copy
fn last(self) -> T?                         # T: Copy
fn binary_search(self, target: T) -> int ! int    # T: Order
```

`first` and `last` copy the corresponding element or return `None` for
an empty sequence. On input sorted in ascending order, `binary_search`
returns `Ok(index)` for a match or `Err(insertion_index)` on a miss.

Both spans provide `position(self, pred: (T) -> bool) -> int?`, which
returns the first matching index or `None`. For `T: Copy`, `view mut [T]`
also provides `fill(mut self, value: T) -> void` to overwrite every element
and `copy_from(mut self, src: [T]) -> void` to copy elements in order.
`copy_from` traps if the lengths differ.

### Recoverable slices and disjoint halves

The same spelling works on arrays, lists and spans. A shared span
cannot grant exclusive access. All results borrow the original storage.

| Expression | Result |
|---|---|
| `xs.try_slice(r)` | `view [T] ! SliceError` |
| `mut xs.try_slice(r)` | `view mut [T] ! SliceError` |
| `xs.split_at(i)` | `(view [T], view [T])` |
| `mut xs.split_at(i)` | `(view mut [T], view mut [T])` |

`try_slice` uses the [same bounds](../spec/07-numerics-and-text.md#slicing)
as brackets but reports invalid bounds instead of trapping. Write
`var tail = mut xs.try_slice(start..)?` to propagate the error.

`split_at` lends `0..i` and `i..xs.len()` in constant time. It traps unless
`0 <= i <= xs.len()`. Either half can be empty. Use it when both halves
must stay live: separate ranges don't establish disjoint loans. The
disjointness proof survives wrappers that expose the same checked split.

```vero
fn main() {
    var xs = [1, 2, 3, 4]
    var (left, right) = mut xs.split_at(2)
    right.copy_from(left)
    assert(xs[2] == 1 and xs[3] == 2)
}
```

### Range groups

```vero
fn chunks(self, size: int) -> opaque Cursor[view [T]] from self
fn windows(self, size: int) -> opaque Cursor[view [T]] from self
```

`xs.simd_chunks.[N]()` returns a pair: a built-in traversal of complete
`Simd[T, N]` groups and a view of the remaining elements. The shared form
lends read access and returns a `view [T]` tail. Exclusive traversal lends
writable groups and returns a disjoint `view mut [T]` tail. These groups
are storage projections, not a promise of a user-callable `next`.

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

- `List.[int].new()` starts empty without allocating element storage.
- `List.[int].with_capacity(n)?` starts empty with room for at least `n` items.
- `items.reserve(k)?` makes room for at least `k` **additional** items
  without changing the contents. Reserving within capacity does not allocate.

Neither storage request requires `Copy`. Negative counts trap. Size overflow
and allocation refusal return `AllocationError.Refused` and leave an
existing collection unchanged. Growth may relocate all items. Reserve before borrowing an
entry, element, or column, not during the borrow.

### List

List and deque elements must be [`Storable` or `Copy`](../spec/03-data-and-containers.md#independent-storage).
For example, a `Str` copied out of a list still needs the original text,
but no longer needs the list. A helper can express that difference directly:

```vero
fn at(rows: List[Str], i: int) -> Str from value rows[*] { return rows[i] }
fn prefix(rows: List[Str], n: int) -> view [Str] from rows { return rows[..n] }
```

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
fn extend(mut self, items: [T]) -> void ! AllocationError
fn extend_reserved(mut self, items: [T]) -> void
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

`Cursor` is the protocol for advancing state. Arrays, lists, maps and
sets have direct traversal over storage. Read with `for x in xs`, update
with `for x in mut xs` where permitted, or consume with `for x in take xs`.

### Deque

As with a [list](#list), copying or popping a view preserves its original backing.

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

`Deque[T]` supports shared, exclusive and consuming traversal in
front-to-back order with no intermediate collection. Taking traversal
transfers each visited item, destroys any unvisited suffix on early exit,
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
fn len(self) -> int
```

A table owns one contiguous column per eligible row field. The table
and both range views count rows with `len()` and test for zero rows with
`is_empty()`. Use `table.span()` for a shared `TableSpan[T]` and
`mut table.span()` for a `MutTableSpan[T]`. A visible field `f: F`
projects to a shared `view [F]` with `rows.f`. Use `mut rows.f` to lend
a writable column. Distinct columns can be used concurrently. Shape
changes require affected loans to end.

On a table or row view, `rows.split_at(i)` returns two shared row views.
`mut rows.split_at(i)` requires writable rows and returns two disjoint
exclusive row views. Both split the current rows into `0..i` and
`i..len()` in O(1), trapping unless `0 <= i <= len()`.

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

`view mut [T]`, `List[T]`, and `Array[T, N]` provide:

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

### Building collections

`List.from[T: Copy](items: [T]) -> List[T] ! AllocationError`
copies a span or array in order. It takes linear time and leaves the
input intact on refusal. For a fixed batch of `Copy` values, prefer
`List.from([1, 2, 3])?`: it knows the length before allocating. The
whole array is evaluated before the call.

For owners or conditional work, start with `new()` and use `push` on
a list or byte buffer, or `insert` on a map or set.

```vero,check
fn names() -> List[Text] ! AllocationError {
    var result = List.[Text].new()
    result.push(text("build")?)?
    result.push(text("test")?)?
    return take result
}
```

If the first push fails, it drops the rejected name and `?` skips the
second acquisition. On either failure the partial list drops before the
caller handles the error. Handle refusal inside the function to keep the
prefix. Use `push_recover` or `insert_recover` to keep the rejected input too.

### Traversal search

`Range[int]` supplies integers in increasing order. For a cursor, use
`for item in mut scan { if matches(item) { break } }` to stop at the first
match without collecting or requesting another item. To accumulate a
result, keep the accumulator outside the body. For fallible items, handle
`Err` explicitly before updating it. See [scoped iteration](../spec/05-generics-and-traits.md#scoped-iteration).

### Map entries

For `Map[K, V]`, keys implement `Equal` and `Hash`. Each of `K` and `V`
must be `Storable` or `Copy`. A map with a view on either side is itself a
view, even when empty. It cannot go in an owning struct, an owned closure
or a spawned task.

`Map[Str, int]` borrows key bytes. `Map[Str, Str]` borrows key and value
bytes separately. `contains`, `get`, `inspect`, `entry` and `remove` use
the query only to find the entry. After the map is dropped, a value from
`get` or `remove` keeps the value bytes live, not the query or key bytes.
In contrast, `insert`, `insert_recover` and both `entry_or_insert` forms
can store an incoming `Str` key. Its backing must survive the map even
when you expect a hit. On refusal, the key and value returned by
`insert_recover` each keep their own backing.

A `Map[Text, Str]` owns its keys but borrows the bytes of its values.
`set`, `insert` and `insert_recover` retain the value’s backing, not a copy of
the bytes. A result of `get` or `remove` can outlive the map but not that
backing. A helper returning such a result declares `from value self`.
Replacing or removing one key does not release a particular backing loan.
A copy from `inspect` or `entry` keeps the value’s backing, not the slot.
This also applies when indexing an array or span of maps. Writes through `entry` survive early return and
failure. Declare the same writeback as for `set` in a helper that stores
a borrowed value. Both an eager default and the result of a lazy factory
contribute value backing.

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
fn each_entry(mut self, visit: (K, mut V) -> Control) -> void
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

`for (k, v) in map` borrows live entries without copying keys or values.
`for (k, v) in take map` transfers each visited pair and destroys unvisited
entries on early exit. `map.keys()` and `map.values()` are built-in storage traversals that borrow the map without allocating.
Use `for v in mut map.values()` to update values. When the update also
needs the key, use `for (k, mut v) in mut map` or `map.each_entry`.
Copying `k` into `v` makes subsequent value copies depend on the key's
backing too. Neither form permits structural changes or key mutation;
see [resident key stability](#resident-key-stability).

### Set membership

For `Set[T]`, elements implement `Equal`, `Hash` and `Storable`.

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
`None` on a miss. A set lends elements for reading or transfers them
on consuming traversal, dropping unvisited elements on early exit. It
never lends writable keys.

For both maps and sets, `capacity()` counts live entries, not raw hash
slots. Removal can reduce this guarantee because a deleted slot may not
be reusable by the next key. Insertion or reservation can rebuild the
table at the same size to clear deleted slots. Rebuilding moves entries
using stored hashes without calling user `Hash` or `Equal` methods.

### Resident key stability

A key's `Equal` and `Hash` results must stay invariant throughout its stay in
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
- Both `Sender[T]` and `Receiver[T]` implement `Send` and `Share` when
  `T: Send`. Receiving transfers the item rather than lending it.
- `Arena` and `ArenaVal[T]` are neither `Send` nor `Share`.
