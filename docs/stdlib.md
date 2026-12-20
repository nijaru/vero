# Vero standard library

## Module Map

| Module | Owns | Compatibility and cross-module APIs |
|---|---|---|
| [`std.collections`](#stdcollections) | Containers (`List`, `Deque`, `Map`, `Set`, `Table`), spans, and traversal traits | Re-exports `Box`, `Pool`, `Id`, `PoolView`, `PoolError`, and `AllocationError` from `std.mem`. |
| [`std.map`](#stdmap) | Fallible updates from integer or borrowed text keys | Re-exports `Map` from `std.collections`. |
| [`std.mem`](#stdmem) | Allocation errors, boxes, arenas, pools, and raw span construction | Re-exports the raw pointer types from `std.ffi`. |
| [`std.ffi`](#stdffi) | Raw pointer types and C ABI types | Raw pointer operations are also described under `std.mem`. |
| [`std.ops`](#core-traits) | Core comparison, hashing, and cloning traits and comparison `Ordering` | `Hasher` is in `std.collections`. |
| [`std.text`](#stdtext) | UTF-8 and byte text types, text sinks, parsing, presentation, and formatting | `Bytes` is `List[u8]`; `print` accepts a `TextSink` or `std.io.Write`. |
| [`std.fmt`](#stdfmt) | Streaming alignment, radix and fixed-point adapters | Implements `std.text.Display` for use with any `TextSink`. |
| [`std.json`](#stdjson) | Bounded validation, indexed views, and streaming JSON output | Borrows UTF-8 `Str`; file I/O and typed interpretation are separate. |
| [`std.io`](#stdio) | `IoError`, reader and writer traits, progress helpers, and process standard streams | Files in `std.fs` implement the stream traits. |
| [`std.query`](#stdquery) | Streaming line selection | `find` lends the first match; `max_by` returns independent text. |
| [`std.buffer`](#stdbuffer) | Bounded input and output buffering | `Reader[R]` implements `Read`; `Writer[W]` implements `Write` and `TextSink`, plus `ProgressWrite` when `W` does. |
| [`std.fs`](#stdfs) | Files, directory operations, and filesystem metadata | Uses `std.io.IoError`, `Write`, and `Output`. |
| [`std.path`](#stdpath) | Lexical path operations | Does not access the filesystem. |
| [`std.env`](#stdenv) | Process arguments, environment variables, and directory discovery | Does not mutate the process environment. |
| [`std.process`](#stdprocess) | Child command execution and process exit | Captures output as `std.text.Bytes`. |
| [`std.net`](#stdnet) | Numeric socket addresses and TCP/UDP sockets | Uses `std.io.IoError` and writer traits. |
| [`std.math`](#stdmath) | Scalar math and mathematical constants | Uses the built-in numeric types. |
| [`std.sync`](#stdsync) | Shared ownership, atomics, mutexes, task scopes, and channels | Its atomic `Ordering` is distinct from `std.ops.Ordering`. |
| [`std.time`](#stdtime) | Wall and monotonic clocks, durations, and sleeps | Supplies deadlines for `std.sync` scopes. |
| [`std.simd`](#stdsimd) | SIMD vectors, masks, and lane operations | Operates on built-in scalar lanes. |
| [`std.compute`](#stdcompute-and-stdgpu) | Host-side compute placement, storage, and transfers | Works with kernels from `std.gpu`. |
| [`std.gpu`](#stdcompute-and-stdgpu) | Explicit device kernels and device operations | Shares device storage and views with `std.compute`. |
| `std.prelude` | Explicit access to prelude names | Re-exports common names; it does not own their contracts. |

## Naming and API conventions

Use short names that read well with their package or receiver. Name a type
for what it represents and a method for what it does. Prefer `File.read`
and `List.push` to names that repeat the receiver. Use `snake_case` for
functions and methods and `UpperCamelCase` for types.

Use `get` for an optional value or view. For scoped access to a stored
place, use `inspect` to yield a read loan and `entry` to yield an exclusive
loan. Use a verb such as `remove` or `into_*` to acquire ownership.
Use `as_*` for views, `to_*` for owned conversions, and `try_*` for recoverable
failure alongside a plain convenience. Operations that are naturally
fallible, such as opening a file, may use a plain name and a typed error.
Document units, allocation, effect order, refusal state, and completion
where callers depend on them.

Signatures here qualify methods with their receiver type for lookup.
For example, `fn Items.next(...)` denotes a method declared as
`fn next(...)` inside an `impl` block, not a dotted declaration in source.

The parameter names in these signatures are also argument labels, including
on compiler intrinsics. For example, `int.parse(s: "3")`,
`1.wrapping_add(other: 2)` and `math.sqrt(x: 9.0)` use the same operations
as their positional forms. Arguments evaluate once in written order.

Borrowed results use `from` to name their backing input. A dependent view
can be projected and passed onward while that source is valid and
available for the required access. A mutable view grants exclusive
access. Obtaining another exclusive view of the same storage requires a
checked disjoint split or release of the first view.

`Option[T]` (also `T?`) has prelude constructors `Some(x)` and `None`.
`Result[T, E]` (also `T ! E`) has prelude constructors `Ok(x)` and
`Err(e)` and is `@must_use`. Postfix `?` propagates absence or error
to the corresponding outer wrapper. See
[typed propagation](spec/04-control-and-errors.md#result-first-error-handling).

### Prelude helpers

`fn assert(cond: bool) -> void` does nothing when `cond` is true and traps
when it is false in every build, including test builds.
Standard library error types implement `Debug`.
Payload-bearing errors such as `SendError[T]` require their payload
types to implement `Debug`.

### Option and Result

```vero
# Option[T]
fn is_some(self) -> bool
fn is_none(self) -> bool
fn map[U](take self, f: (take T) -> U) -> Option[U]
fn and_then[U](take self, f: (take T) -> Option[U]) -> Option[U]
fn ok_or[E](take self, take err: E) -> Result[T, E]

# Result[T, E]
fn is_ok(self) -> bool
fn is_err(self) -> bool
fn map[U](take self, f: (take T) -> U) -> Result[U, E]
fn map_err[F](take self, f: (take E) -> F) -> Result[T, F]
fn and_then[U](take self, f: (take T) -> Result[U, E]) -> Result[U, E]
```

The predicates borrow the receiver. `map` and `and_then` consume it and
pass the `Some` or `Ok` payload to `f`, leaving `None` or `Err` unchanged.
`map` wraps the new value; `and_then` returns the callback's result directly.
`map_err` transforms only `Err`. `ok_or` turns `Some(x)` into `Ok(x)` and
`None` into `Err(err)`. It takes `err` even on success.

### Integer methods

For `T` in `int`, `uint`, `i8`, `i16`, `i32`, `i64`, `u8`, `u16`, `u32`, `u64`:

```vero
fn try_add(self, rhs: T) -> T ! NumericError
fn try_sub(self, rhs: T) -> T ! NumericError
fn try_mul(self, rhs: T) -> T ! NumericError
fn saturating_add(self, rhs: T) -> T
fn saturating_sub(self, rhs: T) -> T
fn saturating_mul(self, rhs: T) -> T
```

When the mathematical result falls outside the range of `T`, `try_`
returns a `NumericError` and `saturating_` clamps to the nearest endpoint.
For example, `0u8.saturating_sub(1)` returns `0u8`.

The same types provide wrapping arithmetic and bit operations:

```vero
fn wrapping_add(self, other: T) -> T
fn wrapping_sub(self, other: T) -> T
fn wrapping_mul(self, other: T) -> T
fn wrapping_shl(self, count: T) -> T
fn wrapping_shr(self, count: T) -> T
fn count_ones(self) -> T
fn popcount(self) -> T
fn leading_zeros(self) -> T
fn trailing_zeros(self) -> T
fn rotate_left(self, count: T) -> T
fn rotate_right(self, count: T) -> T
fn swap_bytes(self) -> T
```

Wrapping addition, subtraction and multiplication keep the low `W` bits, where
`W` is the bit width of `T`. Both shifts use `count & (W - 1)`, even
for negative counts. The left shift discards bits shifted out. The right
shift copies the sign bit for signed integers and shifts in zeros otherwise.
For example, `3u8.wrapping_shl(8)` is `3` and `(-128i8).wrapping_shr(-1)`
is `-1`. The ordinary [checked operators](spec/07-numerics-and-text.md#defined-numerics)
still trap on invalid counts.

`count_ones` counts set bits in the `W`-bit representation, including the
sign bit: `(-1i16).count_ones()` is `16i16`. `popcount` is equivalent.
`leading_zeros` and `trailing_zeros` count consecutive zero bits from the
most and least significant end, respectively. Both return `W` for zero.
Rotations wrap bits around the opposite end, masking the count like the
wrapping shifts. `swap_bytes` reverses byte order, leaving 8-bit values
unchanged. These scalar operations are total, allocate nothing and are
available in portable functions.

## Core traits

`std.ops` exports the comparison traits, `Ordering`, and the fixed
[operator traits](spec/05-generics-and-traits.md#fixed-operator-traits-and-scalar-const-fn).
Each binary trait requires `fn name(self, other: Self) -> Self`:
`Add.add`, `Sub.sub`, `Mul.mul`, `Div.div`, `Rem.rem`, `BitAnd.bit_and`,
`BitOr.bit_or`, `BitXor.bit_xor`, `Shl.shl`, and `Shr.shr`.
`Neg.neg` and `BitNot.bit_not` require `fn name(self) -> Self`. These
signatures do not promise purity, allocation behavior or portability.
`std.collections` exports `Hasher`.

```vero
pub trait Clone {
    fn clone(self) -> Self
}

pub trait TryClone {
    type Error
    fn try_clone(self) -> Self ! Self.Error
}

pub trait Equal {
    fn eq(self, other: Self) -> bool
}

pub enum Ordering { Less, Equal, Greater }

pub trait PartialOrder {
    fn partial_cmp(self, other: Self) -> Ordering?
}

pub trait Order: Equal {
    fn cmp(self, other: Self) -> Ordering
}

pub trait Hasher {
    fn write(mut self, bytes: Span[u8]) -> void
}

pub trait Hash: Equal {
    fn hash[H: Hasher](self, mut hasher: H) -> void
}

pub trait Debug {
    fn debug[S: TextSink](self, mut sink: S) -> void ! S.Error
}

pub trait Display {
    fn display[S: TextSink](self, mut sink: S) -> void ! S.Error
}
```

`Clone` and `TryClone` produce another owner by the type's explicit
cloning contract. A refusal from `TryClone` leaves the source valid.
`Equal` is an equivalence relation, and `Order` is a total order
whose equal comparison agrees with `Equal`. Every `Order` type
implements `PartialOrder` by returning `Some(self.cmp(other))`.
`PartialOrder` returns `None` for unordered operands. Equal values
feed the same bytes to the hasher. `Debug` and `Display` borrow the
value and stream UTF-8 under the [text sink contract](#presentation).

All built-in scalars (`bool`, integers including `int` and `uint`,
`f32`, and `f64`), `Str`, and `Text` implement `Debug` and
`Display`. `bool`, integers, `Str`, and `Text` implement
`Equal`, `Order`, and `Hash`. Booleans order false before true.
Text and string views order lexicographically by UTF-8 bytes and use
the same bytes for equality and hashing, without normalization.
`f32` and `f64` implement `PartialOrder`, with NaN unordered.

`Array[T, N]`, `List[T]`, `Span[T]`, `MutSpan[T]`, `Map[K, V]`,
`Set[T]`, `Box[T]`, `Option[T]`, `Result[T, E]`, and tuples
implement `Debug` when their component types implement it.
Arrays, lists, spans, mutable spans, boxes, options, results, and
tuples implement `Equal`, `Order`, and `Hash` when their components
satisfy the corresponding traits. Sequences compare lexicographically,
boxes by payload, tuples by position, and wrappers by case then payload
(`None` before `Some`, `Ok` before `Err`). Maps and sets have
content equality independent of insertion order. Maps require equality
on values as well as the key bounds of the map, and sets use the
element equality required by the set.

## `std.collections`

| Type | Contract |
|---|---|
| `List[T]` | Growable contiguous ownership. Length and capacity count elements. `push` adds an owner and `pop` returns the last one, if any. |
| `Deque[T]` | Growable ring buffer with ownership at both ends. |
| `Span[T]` | Shared dependent view over initialized elements. Copying the view keeps the same backing dependency. |
| `MutSpan[T]` | Exclusive dependent view over initialized elements. Moving it transfers the access. |
| `Map[K, V]` | Owns keys and values. Lookup uses `Equal` and `Hash`. Entry access yields the stored place. |
| `Set[T]` | Owns unique elements under the same equality and hashing rules. |

`std.collections` also exports [`Box[T]`](#box) and the pool types from `std.mem`.

On `Array[T, N]` and `List[T]`, these operations take constant time.

```vero
fn len(self) -> int
fn span(self) -> Span[T] from self
fn span_mut(mut self) -> MutSpan[T] from self
```

Calls at independently known span parameters can
[form these views automatically](spec/02-ownership-and-borrowing.md#call-site-span-views),
with `mut` for exclusive access. Both forms preserve the backing
dependency and allocate no storage.

`MutSpan[T].as_span(self) -> Span[T] from self` lends a shared view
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
[range checks below](#slicing).

```vero
# Array[T, N] and Span[T]
fn split_at(self, mid: int) -> (Span[T], Span[T]) from self
# List[T] and MutSpan[T]
fn split_at(mut self, mid: int) -> (MutSpan[T], MutSpan[T]) from self
```

Both forms return disjoint views of `0..mid` and `mid..len()` in constant
time and trap unless `0 <= mid <= len()`. Either half can be empty. To
split a list for reading, use `list.span().split_at(mid)`. Both views keep
the source dependency. The disjointness proof survives wrappers that
expose the same checked split.

### Span groups

```vero
# Span[T]
fn chunks(self, size: int) -> opaque Each[Span[T]] from self
fn windows(self, size: int) -> opaque Each[Span[T]] from self
```

`chunks` visits consecutive nonoverlapping groups, including a shorter
final group if needed. `windows` visits only full groups, advancing one
element at a time. On five elements, size two gives three chunks or four
windows. Empty input gives no visits. Both trap at construction for
`size <= 0`. Construction and each step take constant time and space:
no allocation, element copy or `Copy` bound. The traversal keeps the
source loan and each visit lends a shared span for the visit only.

### Collection capacity

`List`, `Deque`, `Map`, `Set`, `Table`, and `Pool` share the same sizing
operations. `is_empty(self) -> bool` tests whether `len()` is zero.
`clear(mut self) -> void` removes all items from a `List`, `Map`, `Set`,
`Table`, or `Pool`. `capacity()` reports the total number of live items the
collection can hold without allocating more storage. It counts entries
for maps, rows for tables, and usable slots for pools. The query takes
constant time. `new(capacity: n)` creates an empty collection with room for at
least `n` items. `reserve(k)` makes room for at least `k` additional items
without changing the contents. Neither requires `Copy`. A zero count
needs no storage, and reserving within capacity does not allocate.

Negative counts trap even in `try_` calls. Size overflow and allocation
refusal trap in `new(capacity: n)` and `reserve(k)`. `try_new` and `try_reserve`
return `AllocationError.Refused` instead and leave an existing collection
unchanged. Growth may relocate all items. Reserve before borrowing an
entry, element, or column, not while that borrow is live.

### List

Use `rows.push(take row)?` to append an owner. If the list cannot grow,
`push` and `insert` leave the list unchanged, drop the incoming item and
report `AllocationError.Refused`. Use `push_recover` when the caller needs
the same item back on refusal. Neither operation copies it for retry.
`pop` transfers the last element if present.

```vero
fn new(capacity: int = 0) -> List[T]
fn capacity(self) -> int
fn try_new(capacity: int) -> List[T] ! AllocationError
fn reserve(mut self, additional: int) -> void
fn try_reserve(mut self, additional: int) -> void ! AllocationError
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
cannot grow the list. The [binary encoder](../tests/fixtures/inventory/src/wire/lib.vro)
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

`std.collections` exports `Control`, `Each`, `EachStream`, `EachMut`,
and `EachTake`. Arrays, lists, and spans implement the applicable stable
[iteration traits](spec/05-generics-and-traits.md#scoped-iteration).
Lists, maps, and sets also implement `EachTake`. Maps and sets implement
`Each` (see [Map entries](#map-entries) and
[Set membership](#set-membership)). A stable lookup can yield a read or
mutable place via an accessor, or return `Option[View] from self`
when it produces a view. Growth or transfer that would invalidate a
loan requires that loan to end.

### Deque

```vero
fn new(capacity: int = 0) -> Deque[T]
fn capacity(self) -> int
fn try_new(capacity: int) -> Deque[T] ! AllocationError
fn reserve(mut self, additional: int) -> void
fn try_reserve(mut self, additional: int) -> void ! AllocationError
fn len(self) -> int
fn is_empty(self) -> bool
fn push_front(mut self, take item: T) -> void
fn push_back(mut self, take item: T) -> void
fn try_push_front(mut self, take item: T) -> void ! (AllocationError, T)
fn try_push_back(mut self, take item: T) -> void ! (AllocationError, T)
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
The `try_` variants leave the deque unchanged and return the unaccepted
item on refusal. The plain variants trap. Pops transfer the element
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
fn new(capacity: int = 0) -> Table[T]
fn capacity(self) -> int
fn try_new(capacity: int) -> Table[T] ! AllocationError
fn reserve(mut self, additional: int) -> void
fn try_reserve(mut self, additional: int) -> void ! AllocationError
fn push(mut self, take row: T) -> void
fn try_push(mut self, take row: T) -> void ! (AllocationError, T)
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
fields or publishing a new row count. On refusal, `try_push` frees
staged storage and returns the unaccepted row with the table unchanged.
`push` traps on refusal. `swap_remove` traps unless `0 <= index < len()`.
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
fn sort(mut self, by: (T, T) -> Ordering = Order.cmp) -> void
fn try_sort(mut self, by: (T, T) -> Ordering = Order.cmp) -> ! AllocationError
fn sort_unstable(mut self, by: (T, T) -> Ordering = Order.cmp) -> void
```

`swap` exchanges two elements in constant time. It traps if either index
is out of bounds, even if the indices are equal. Equal in-bounds indices
leave the element untouched. `reverse` takes linear time. Neither operation
allocates.

All three sorts require `T: Order` only when `by` is omitted. A supplied
comparator, as in `rows.sort(by: |a, b| Order.cmp(a.name, b.name))`,
gets two read borrows whose backing cannot escape the call.

`sort` is stable: elements that compare `.Equal` keep their relative
order. It takes O(n log n) time and O(n) scratch storage for `n` elements,
traps on allocation refusal and allocates nothing for fewer than two
elements. `try_sort` has the same stability and cost. It prepares scratch
before any comparison or rearrangement. On refusal it returns the error
without calling the comparator or changing the sequence. This guarantee
does not cover effects of the comparator.
`sort_unstable` may reorder equal elements. It uses no heap scratch,
at most O(log n) stack and O(n log n) worst-case comparisons.
All reordering operations exclusively borrow the receiver and relocate elements
without copying or dropping them, including affine elements.

### List and map constructors

`List.from[T: Copy](items: Span[T]) -> List[T]` creates an independent list
by copying elements in order. It takes linear time and traps on allocation
refusal. A span or an array such as `List.from([1, 2, 3])` can supply the input.

`List.of(a, b)` appends one item per argument. `Map.of((k1, v1), (k2, v2))`
inserts one key-value pair per argument, and `Set.of(a, b)` inserts one
item per argument. Each argument is evaluated and stored or inserted
before the next one. Equal keys or set items follow `insert` semantics:
the last wins, and the displaced entry is dropped.

These homogeneous constructors accept any number of arguments, including
zero when the type is known. Use `List[T].of(...)`, `Map[K, V].of(...)`, or
`Set[T].of(...)` to supply the types explicitly, or let the arguments or
expected collection type supply them. Ordinary consuming-argument rules
apply to each item or pair. Construction takes the cost of storing or
inserting the entries and traps on allocation refusal.

### Traversal search

`Range[int]` implements `Each[int]`, not `EachMut` or `EachTake`.
It generates [successive integers](spec/07-numerics-and-text.md#ranges)
in constant space without allocating or computing the range length.
An open range can stop at the first match just like a bounded one.

`Each[Item, E]` and `EachStream[Item, E]` offer two lazy adapters:

```vero
fn filter(self, pred: (Item) -> bool) -> opaque Each[Item, E] from self, pred
fn map[Out](self, f: (Item) -> Out) -> opaque Each[Out, E] from self, f

fn filter(mut self, pred: (Item) -> bool) -> opaque EachStream[Item, E] from self, pred
fn map[Out](mut self, f: (Item) -> Out) -> opaque EachStream[Out, E] from self, f
```

Construction does not visit any items. A traversal calls `pred` once per
input and forwards only matches. `map` calls `f` once per forwarded item
and lends its result for the downstream visit. A mapped view may borrow the
input but cannot escape that visit. The adapter retains the source and
callback loans. A temporary or explicitly moved source lives in the adapter
itself: `(take xs).map(f)` consumes `xs` but keeps any loans it carries.
An adapter that borrows a scoped callback cannot escape the call, even
with a `from` clause.

An `Each` chain starts a new traversal on each use. An `EachStream`
chain advances the same cursor. Bind it with `var` to resume it. This
prints the first warning only if it occurs again:

```vero
import std.io.stdin

fn main() {
    var lines = stdin().lines()
    var warnings = lines.filter(|s| s.starts_with("W ")).map(|s| s.slice(2..))
    let Some(first) = warnings.find_map(|s| Some(Text.from(s)))? else { return }
    if warnings.any(|s| s == first.str())? {
        print(first.str())?
    }
}
```

The chain borrows `lines` exclusively, not the predicate's storage.
Finish using the chain before advancing `lines` directly. The mapped
slice lasts only for the visit. A stream adapter does not promise
`LineSource.next`: its mapped item might be a temporary.

For example, `xs.filter(|x| x > 0).map(|x| x * 2).fold(0, |s, x| s + x)`
sums twice the positive items. A `for` loop over the same adapters can
`break` without requesting another input. Both adapters forward `.Stop`
and producer errors unchanged. Statically dispatched chains use no heap
iterator, intermediate collection or indirect callback dispatch.

`Each[Item, E]` provides the following search helpers using a shared
receiver. `EachStream[Item, E]` provides the same search signatures with
`mut self`.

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

`find` calls `visit_match` on the first match within the visit and
returns whether it found one. `find_map` returns the first independent
owned projection. Neither helper allows a visit loan to escape.
On `EachStream` a match stops with the cursor immediately past that
item and unread buffered input intact for a subsequent search.
Traversal failure propagates unchanged. For a fallible projection,
`Some(Err(e))` is a match: the search stops, and the caller handles
`e` separately from a read error. Neither the success nor the error
can borrow the visited line. To borrow the current line from a retaining
cursor instead, use [`std.query.find`](#stdquery).

The same receiver rules apply to folds. For infallible traversals:

```vero
fn fold[Acc](self, take init: Acc, step: (take acc: Acc, item: Item) -> Acc from value acc) -> Acc from value init
fn try_fold[Acc, F](self, take init: Acc, step: (take acc: Acc, item: Item) -> Acc ! F from value acc) -> Acc ! F from value init
```

Each step takes the previous accumulator and borrows the next item. An
empty traversal returns `init`, so the result can retain the initial
accumulator’s backing, not a loan of the traversal. A step may pass
that backing on in its result (including a step error), but cannot borrow
its own accumulator slot or the visited item.
`try_fold` stops at the first step error.
For fallible traversals, the traversal error `E` stays outermost: `fold`
returns `Acc ! E` and `try_fold` returns `Result[Acc, F] ! E`. A step
failure is `Ok(Err(f))`, distinct from a traversal failure `Err(e)`.

### Map entries

For `Map[K, V]`, keys implement `Equal`, `Hash` and `Storable`. Values must
be `Storable` or `Copy`. Lookup borrows the query; insertion takes the key
and value.

A `Map[Text, Str]` owns its keys but borrows the bytes of its values.
`set`, `insert` and `try_insert` retain the value’s backing, not a copy of
the bytes. A result of `get` or `remove` can outlive the map but not that
backing. A helper returning such a result declares `from value self`.
Replacing or removing one key does not release a particular backing loan.
A copy from `inspect` or `entry` keeps the value’s backing, not the slot.
This also applies when indexing an array or span of maps. Writes through `entry` survive early return and
failure. Declare the same writeback as for `set` in a helper that stores
a borrowed value. An eager entry default also contributes its backing.

```vero
fn new(capacity: int = 0) -> Map[K, V]
fn capacity(self) -> int
fn try_new(capacity: int) -> Map[K, V] ! AllocationError
fn reserve(mut self, additional: int) -> void
fn try_reserve(mut self, additional: int) -> void ! AllocationError
fn len(self) -> int
fn contains(self, key: K) -> bool
fn get(self, key: K) -> Option[V]    # Requires V: Copy.
accessor inspect(self, key: K) -> read V
fn insert(mut self, take key: K, take value: V) -> void
fn try_insert(mut self, take key: K, take value: V) -> void ! (AllocationError, K, V)
accessor entry(mut self, key: K) -> mut V
accessor always entry_or_insert(mut self, take key: K, take default: V) -> mut V
accessor always entry_or_insert_with(mut self, take key: K, make: () -> V) -> mut V
fn remove(mut self, key: K) -> Option[V]
fn retain(mut self, keep: (K, V) -> bool) -> void
fn keys(self) -> opaque Each[K] from self
fn values(self) -> opaque Each[V] from self
fn values_mut(mut self) -> opaque EachMut[V] from self
fn each_entry_mut(mut self, visit: (K, mut V) -> Control) -> void
```

`Map[Text, V]` also accepts borrowed `Str` keys for `get`, `contains`,
`inspect`, `entry`, and `remove` without copying the key. `retain` keeps
only entries for which `keep` returns `true`. With the [`std.map.Key`](#stdmap)
bound, all five operations accept `K.Query` so a generic helper can use
the same borrowed query for reading, updating and removing an entry.

`len` counts entries. `get` returns a copy of the value or `None`.
It never clones the value or borrows the map slot. For a non-`Copy`
value, use `inspect` to read it, `entry` to modify it, or `remove` to
take ownership. On a hit, `inspect` yields a read place and holds a shared loan
on the map until the body exits. `entry` yields the existing place
exclusively and structural changes wait until the accessor resumes.
Both accessors support affine and `Copy` values and skip the body on a miss.
`entry_or_insert` hashes and looks up the key once. On a hit, it drops the
incoming default and key, keeping the resident key and yielding the resident
value exclusively. On a miss, it inserts the two incoming owners and yields
the new value exclusively, trapping on allocation refusal. Both paths
lend the slot once and hold an exclusive loan on the map for the body:

```vero
with mut count = counts.entry_or_insert(key, 0) {
    count += 1
}
```

`entry_or_insert_with` lends the same exclusive place but calls `make()`
only on a miss, avoiding construction of an unused default.

Insertion replaces an equal entry and destroys the displaced key and
value. If growth or compaction fails, `insert` traps and `try_insert`
returns both unaccepted owners without changing the map.
For `V: Storable`, [`insert_or_drop`](../stdlib/map.vro) takes the same
owned arguments but destroys both on refusal and returns only
`AllocationError`. It neither probes first nor copies a borrowed key.
Use `try_insert` to retry with the original inputs.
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
fn new(capacity: int = 0) -> Set[T]
fn capacity(self) -> int
fn try_new(capacity: int) -> Set[T] ! AllocationError
fn reserve(mut self, additional: int) -> void
fn try_reserve(mut self, additional: int) -> void ! AllocationError
fn len(self) -> int
fn contains(self, item: T) -> bool
fn insert(mut self, take item: T) -> bool
fn try_insert(mut self, take item: T) -> bool ! (AllocationError, T)
fn remove(mut self, item: T) -> Option[T]
fn is_subset(self, other: Set[T]) -> bool
# T: Copy
fn union(self, other: Set[T]) -> Set[T]
fn intersection(self, other: Set[T]) -> Set[T]
fn difference(self, other: Set[T]) -> Set[T]
```

`Set[Text]` accepts borrowed `Str` arguments for `contains` and `remove`
without copying the key. `is_subset` tests whether every element of `self`
is in `other`. `union`, `intersection`, and `difference` return new sets
containing elements in either set, in both, or in `self` only, respectively.

`len` counts elements. `contains` tests for an equal element.
Insertion returns `true` for a new element. On an equal hit it replaces
and destroys the displaced element and returns `false`. On allocation
refusal, `insert` traps and `try_insert` preserves the set and returns the
unaccepted owner. `remove` returns the stored element by ownership or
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

Hosted constructors and growth methods may trap on allocation refusal.
Recoverable variants include `Box.try_new`, `List.try_reserve`,
`List.push_recover`, and `Map.try_insert`. They preserve the original
collection on allocation refusal and return unaccepted owners with a
nonallocating error. Each operation checks required size before
publishing changes. Completed user effects from preparing arguments
still stand.

[Hosted collections](spec/03-data-and-containers.md#allocation-policy-hosted-convenience-over-recoverable-primitives)
use the process allocator. A collection's capacity describes its own
storage, not allocations by elements or callbacks. For example,
`rows.push(Text.from(s))?` can trap while constructing the argument.
Use `rows.push(text(s)?)?` to propagate both failures.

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

## `std.map`

```vero
fn set[K: Key, V: Copy](mut self: Map[K, V] <= value item, query: K.Query, item: V) -> ! AllocationError
```

Call `orders.set(id, value)?` on a writable map. The prelude supplies
`Map`, so no import is needed. An explicit `import std.map.set` also
allows `set(mut orders, id, value)?`. These are [two calls to the same
declaration](spec/01-syntax-and-modules.md#bindings-and-declarations).

The map determines the query type. For every built-in integer key,
`K.Query` is that same integer type. For `Text`, it is `Str`. The
`Key` trait is sealed; custom hashable types still use the ordinary
[map operations](#map-entries).

```vero
fn main() {
    var orders = Map[u64, int].new()
    orders.set(42, 3)?
    orders.set(42, 5)?
    assert(orders.get(42) == Some(5))
}
```

A hit changes the value without allocating or changing the key's
position. A text hit keeps the original key. A text miss copies the
query into independent text before insertion. Neither key allocation
nor table growth changes the map on refusal. The caller can reuse
the input buffer after the call.

A generic helper can read and update with the same query. The map
determines `K` before the query is checked, so an integer literal in
the second call below is checked as a `u64`.

```vero
import std.map.Key
import std.mem.AllocationError

fn replace[K: Key](mut rows: Map[K, int], id: K.Query, value: int) -> int? ! AllocationError {
    let previous = rows.get(id)
    rows.set(id, value)?
    previous
}

fn main() {
    var names = Map[Text, int].new()
    var orders = Map[u64, int].new()
    assert(replace(mut names, "Lima", 4)? == None)
    assert(replace(mut orders, 42, 3)? == None)
    assert(replace(mut orders, 42, 5)? == Some(3))
}
```

The [word counter](../examples/frequency/src/lib.vro) borrows an existing
count with [`entry(word)`](#map-entries) and checks for overflow before
assigning. On a miss it calls `insert_or_drop(text(word)?, 1)?`.
`set` would check for an existing key again before copying the word.

## `std.ffi`

`std.ffi` exports `Ptr[T]`, `MutPtr[T]`, and `CVoid`. `CVoid` is the
opaque C `void` pointee. It has no size or constructible values, and
pointers to it cannot be dereferenced. `Ptr[CVoid]` maps to
`const void *` and `MutPtr[CVoid]` to `void *`. `std.ffi` also exports `CChar`,
`CInt`, `CUInt`, `CLong`, `CULong`, and `CSize` as integer aliases for
the target C types `char`, `int`, `unsigned int`, `long`, `unsigned long`,
and `size_t`, respectively. See
[C ABI mapping](spec/09-representation-and-tooling.md#foreign-interfaces).

## `std.mem`

`std.mem` also exports the raw pointer types from [`std.ffi`](#stdffi).

### Box

`Box[T]` owns one separately allocated value, including an erased value
when the [interface permits it](spec/06-callables-and-erasure.md).
`std.collections.Box` names the same type.

### Raw pointer operations

```vero
fn Ptr.null() -> Ptr[T]
fn MutPtr.null() -> MutPtr[T]
fn Ptr.is_null(self) -> bool
fn MutPtr.is_null(self) -> bool
fn Ptr.cast[U](self) -> Ptr[U]
fn MutPtr.cast[U](self) -> MutPtr[U]
fn MutPtr.as_ptr(self) -> Ptr[T]
```

These address operations are safe and do not access pointee storage.
Casts and `as_ptr` preserve address and provenance, including null.

```vero
unsafe fn Ptr.read_volatile(self) -> T
unsafe fn MutPtr.read_volatile(self) -> T
unsafe fn MutPtr.write_volatile(self, v: T) -> void
```

Volatile reads and writes dereference the pointer. They require `T: Copy`,
an `unsafe` block and the [raw access preconditions](spec/09-representation-and-tooling.md#unsafe-operations).
Each performs one volatile access of a `T` at its natural width and alignment
without changing initialization state, for device-register style MMIO.
Volatile accesses are not elided, merged, or reordered relative to other
volatile accesses; they provide no thread synchronization or device
completion guarantee.

### Raw span access

`Span[T].as_ptr(self) -> Ptr[T]` and
`MutSpan[T].as_mut_ptr(mut self) -> MutPtr[T]` return raw addresses in
constant time. For an empty view they may return null or a
non-dereferenceable sentinel or end address. See the
[foreign caller obligations](spec/09-representation-and-tooling.md#foreign-interfaces)
for non-null requirements and retained addresses.

```vero
unsafe fn Span.from_raw_parts[Owner](owner: Owner, ptr: Ptr[T], len: int) -> Span[T] from owner
unsafe fn MutSpan.from_raw_parts[Owner](mut owner: Owner, ptr: MutPtr[T], len: int) -> MutSpan[T] from owner
unsafe fn Span.from_static_raw_parts(ptr: Ptr[T], len: int) -> Span[T]
```

These constructors take constant time. The owner-backed forms get their
shared or exclusive backing loan from `owner`, respectively. The static
form needs no owner and returns a program-long shared view. Its caller
guarantees initialized, immutable storage for the entire program under the
[raw view preconditions](spec/09-representation-and-tooling.md#unsafe-operations).

### Arena

```vero
fn new(capacity: int) -> Arena
fn alloc[T](self, take v: T) -> ArenaVal[T] from self
fn try_alloc[T](self, take v: T) -> ArenaVal[T] ! (AllocationError, T) from self
fn reset(mut self) -> void
```

`Arena.new` reserves a scoped bump region of the given capacity in
bytes. A negative capacity traps. Allocation through the shared
receiver claims fresh aligned storage without invalidating previous
allocations. `ArenaVal[T]` is an affine owner with direct field access
to its payload and a dependency on the arena. A move transfers the
cleanup obligation. If the payload has trivial destruction, so does
`ArenaVal[T]`. The arena loan then ends at last use, allowing reset
without an explicit drop once derived views and outstanding operations
also finish. If the payload needs destruction, the loan lasts through
lexical cleanup or explicit `drop(take x)`, which destroys it exactly
once. Reset and arena destruction reclaim the region in constant time
after all dependent loans and admitted operations end. `try_alloc`
returns the original unaccepted owner on refusal. `alloc` traps on refusal.

### Pool

```vero
fn new(capacity: int = 0) -> Pool[T]
fn len(self) -> int
fn is_empty(self) -> bool
fn clear(mut self) -> void
fn capacity(self) -> int
fn try_new(capacity: int) -> Pool[T] ! AllocationError
fn reserve(mut self, additional: int) -> void
fn try_reserve(mut self, additional: int) -> void ! AllocationError
fn try_insert(mut self, take item: T) -> Id[T] ! (PoolError, T)
fn get(self, id: Id[T]) -> Option[PoolView[T]] from self
accessor inspect(self, id: Id[T]) -> read T
accessor entry(mut self, id: Id[T]) -> mut T
fn remove(mut self, id: Id[T]) -> Option[T]
```

[Capacity](#collection-capacity) includes reusable slots but excludes
permanently retired slots. Growth preserves all live tokens and never
revives stale ones. A positive reservation that exceeds the safe token
budget counts as a capacity refusal (`AllocationError.Refused` in the
`try_` forms). `try_insert` still reports token exhaustion separately.

`PoolView[T]` is the pool's read-only dependent element view and
projects the visible fields of `T` directly. `inspect` yields the stored
read place for any `T`, including scalars, affine values, and structs
with private fields. `entry` yields the exclusive place. These lookups
and `remove` check the token's pool, slot, and generation. For a stale or
wrong-pool token, the accessors skip the body and the methods return `None`.
`Id[T]` is a 32-bit token with `Copy`, `Equal`, and `Hash` independent
of those traits on `T`. Removal returns the owner and invalidates the
token. `len` counts live items. `clear` destroys them and invalidates
all their tokens. Dropping a pool releases its identity for reuse only
when a fresh generation is available. Recycling never revives a stale
`Id[T]` and does not widen the 32-bit token. `PoolError` distinguishes
allocation refusal from exhausted safe tokens. Both errors preserve the
pool and return the unaccepted item.

## `std.text`

`Text` owns immutable UTF-8 and provides `str() -> Str from self`.
`Str` is a `Copy` view. `bytes() -> Span[u8] from self` is constant-time
on `Str` and `Text`. `Text` and `TextBuilder` also lend a `Str`
[automatically in read contexts](spec/02-ownership-and-borrowing.md#read-text-views). `Str.try_from_bytes(bytes) -> Str ! Utf8Error from bytes`
validates without copying.

On both `Str` and `Text`, `len() -> int` counts UTF-8 bytes and
`is_empty() -> bool` tests for zero bytes. `Str.get(i) -> u8?` returns
the byte at index `i`, even inside a multibyte scalar, or `None` if
`i < 0` or `i >= len()`. All three operations take constant time.

`Text` and `Str` follow the [core trait contracts](#core-traits).

### Slicing

`Str.slice(range) -> Str from self` and
`Str.try_slice(range) -> Str ! SliceError from self` use byte offsets.
`Text` forwards both methods to its `Str` view without copying.
For `Str`, `Span[T]`, and `MutSpan[T]`, `a..b` excludes `b`, `a..` ends at
`len`, and `a..=b` requires `0 <= a <= b < len` before converting the
end to `b + 1`. The resulting half-open bounds must satisfy
`0 <= start <= end <= len`. `Str` also requires both endpoints to be UTF-8
scalar boundaries, even for an empty slice. Inverted or otherwise invalid
ranges trap in `slice` and return `SliceError` in `try_slice`. Successful
slices borrow from the source in constant time without allocating.

### Splitting, trimming, and predicates

These zero-allocation view operations on `Str` and `Text` preserve the
source backing dependency and never copy UTF-8 bytes.

```vero
fn trim(self) -> Str from self
fn trim_start(self) -> Str from self
fn trim_end(self) -> Str from self
fn find(self, needle: Str) -> int?
fn rfind(self, needle: Str) -> int?
fn is_char_boundary(self, index: int) -> bool
fn trim_ascii(self) -> Str from self
fn starts_with(self, prefix: Str) -> bool
fn ends_with(self, suffix: Str) -> bool
fn contains(self, needle: Str) -> bool
fn strip_prefix(self, prefix: Str) -> Option[Str] from self
fn strip_suffix(self, suffix: Str) -> Option[Str] from self
fn split_once(self, sep: Str) -> Option[(Str, Str)] from self
fn rsplit_once(self, sep: Str) -> (Str, Str)? from self
fn lines(self, crlf: bool = false) -> opaque Each[Str] from self
fn split(self, sep: Str? = None) -> opaque Each[Str] from self, sep
```

`find` and `rfind` return the byte offset of the first or last match,
respectively, or `None`. An empty needle matches at `0` and `len()`,
respectively. `rsplit_once` splits around the last match, returning `None`
if absent and `Some((self, ""))` for an empty separator. `is_char_boundary`
tests whether an index is a valid UTF-8 scalar boundary, including `0`
and `len()`. Out-of-range indices return `false`.

`trim` strips leading and trailing Unicode `White_Space` scalars.
`trim_start` strips only the leading run and `trim_end` only the trailing run.

`trim_ascii` strips leading and trailing ASCII whitespace (`' '`, `'\t'`,
`'\n'`, `'\r'`, `'\x0c'`). `strip_prefix` and `strip_suffix` return the
remaining slice on a match and `None` otherwise. `split_once` returns the
`(before, after)` views around the first occurrence of `sep` (for empty
`sep`, `Some(("", self))`), or `None` if absent; both returned views keep
`from self` and can outlive a helper call. `contains` and `split_once`
take worst-case linear time in the combined byte lengths of the input
and search string, including when they share long repeated prefixes.

`lines()` splits on LF and preserves CR, just like file and stdin lines.
Use `lines(crlf: true)` to remove one CR immediately before LF.
An empty `Str` yields zero visits, a final trailing `\n` does not yield an
extra empty line, and a nonempty final line without `\n` is yielded.

`split()` yields nonempty slices separated by runs of Unicode whitespace,
the same set used by `trim`. Empty or all-whitespace input yields no slices.
Passing `None` is the same as omitting the separator.

With a separator, `split` keeps empty fields. For example, `"a  b".split(" ")`
yields `"a"`, `""`, `"b"`, whereas `"a  b".split()` yields just `"a"` and `"b"`.
An empty input yields one empty field. An empty separator traps.

Both forms borrow the input rather than building a list. The cursor also
borrows any supplied separator. Whitespace splitting takes linear time in
the number of input bytes. Both `lines` and `split` follow the [scoped iteration rules](spec/05-generics-and-traits.md#scoped-iteration).

`Span[u8]` provides matching byte-oriented views without UTF-8 validation:

```vero
fn lines(self, crlf: bool = false) -> opaque Each[Span[u8]] from self
fn split(self, sep: u8) -> opaque Each[Span[u8]] from self
fn split_once(self, sep: u8) -> Option[(Span[u8], Span[u8])] from self
```

`Span[u8].lines` applies the same `b'\n'` / `b'\r'` rules as `Str.lines`.
`Span[u8].split` visits `k + 1` byte spans around `sep`, and
`Span[u8].split_once` returns `(before, after)` around the first `sep`
with `from self`. Because `Bytes` is `List[u8]`, callers can invoke these
through `.span()` or at a `Span[u8]` parameter without copying.

To keep lines across calls, advance a mutable view instead of borrowing
a scoped visit. These methods are on the views, not their owners:

```vero
# Str
fn next_char(mut self) -> u32?
fn next_line(mut self, crlf: bool = false) -> Str? from value self
# Span[u8]
fn next_line(mut self, crlf: bool = false) -> Span[u8]? from value self
```

With `var rest = text.str()` or `var rest = bytes.span()`, each
`rest.next_line()` returns the next line under the same rules as `lines()`
and replaces `rest` with the unconsumed suffix. Pass `crlf: true` to
normalize CRLF on that call. A final lone `\r` stays
in the line. An empty view returns `None` and stays empty. Returned lines
depend on the original backing storage, not the cursor, so advancing
`rest` keeps earlier lines valid but mutating their backing is forbidden
until their last use. Each call takes time linear in the bytes consumed
plus constant overhead and uses constant space without copying bytes.

`rest.next_char()` consumes one Unicode scalar (one to four UTF-8 bytes)
and returns its code point as an independent `u32`. It returns `None` on
empty input. It takes constant time without allocating; it does not group
combining characters into grapheme clusters.

`text.join(parts: Span[Str], sep: Str) -> Text` copies the parts into one
owned result, inserting `sep` between adjacent parts, even empty ones. An
empty span gives empty text. It measures the byte count first and reserves
the output once. Work is linear in the part count plus output bytes.
Size overflow and allocation refusal trap.

### Integer parsing

```vero
@derive(Copy, Clone, Equal, Debug)
pub enum ParseIntError { Empty, InvalidDigit, Overflow }

fn T.parse(s: Str, radix: int = 10) -> T ! ParseIntError
```

Each built-in integer scalar type `T` (`int`, `uint`, `i8`, `i16`, `i32`,
`i64`, `u8`, `u16`, `u32`, `u64`) provides `parse`. For example,
`u8.parse("ff", radix: 16)` returns `Ok(255)`. Parsing traps unless `2 <= radix <= 36` and accepts
ASCII `'0'..'9'`, `'a'..'z'`, and `'A'..'Z'` with digit value strictly
less than `radix`. It never trims whitespace, accepts `_` separators, or
strips `0x`/`0b`/`0o` prefixes; call `s.trim()` or `strip_prefix`
explicitly. Empty input returns `Err(.Empty)`. An optional leading `+` is
accepted for all integer types and an optional leading `-` is accepted for
signed types only; a lone sign, `-` on an unsigned type, or any invalid
byte returns `Err(.InvalidDigit)`. Any syntactically valid digit sequence
outside `[T.min, T.max]` returns `Err(.Overflow)`, while `T.min` parses
exactly for signed types without overflowing intermediate magnitude. Both
functions are pure, non-suspending, O(`s.len()`), and allocate nothing.

### Floating-point parsing

```vero
@derive(Copy, Clone, Equal, Debug)
pub enum ParseFloatError { Empty, Invalid }

fn f32.parse(s: Str) -> f32 ! ParseFloatError
fn f64.parse(s: Str) -> f64 ! ParseFloatError
```

Both methods accept a complete ASCII decimal matching
`[+-]?([0-9]+(\.[0-9]*)?|\.[0-9]+)([eE][+-]?[0-9]+)?`.
For example, `+12`, `.5`, `1.` and `-2.5e-3` are valid. Empty input
returns `Err(.Empty)`. Whitespace, `_`, radix prefixes, `NaN`, infinity
spellings and other invalid input return `Err(.Invalid)`.

Conversion rounds directly to the destination precision, nearest with ties
to even. A result that would be infinite returns `Err(.Invalid)`.
Subnormals and underflow to signed zero succeed. Both methods are pure,
non-suspending, take O(`s.len()`) time and allocate nothing. Like
`ParseIntError`, `ParseFloatError` is available from `std.text` and the
prelude.

### ASCII bytes and integer formatting

`u8` provides `is_ascii_digit`, `is_ascii_whitespace`,
`is_ascii_alphabetic`, and `is_ascii_alphanumeric`. These return `bool` and
reject bytes outside ASCII. Whitespace uses the same set as `trim_ascii`.
`to_ascii_lowercase` and `to_ascii_uppercase` return `u8`, changing only
ASCII letters in the opposite case. All six operations take constant time
and allocate nothing.

All built-in integers and both floats provide `to_text(self) -> Text`.
This returns the same spelling as `Display`, including base-ten integers,
in owned storage. It can allocate and traps on allocation refusal. To stream
without creating an owner, call `value.display(mut sink)` instead.

Integers accept an optional base: `to_text(self, radix: int = 10) -> Text`.
It formats exactly, including `i64.min` and `u64.max`. It uses lowercase
`a` through `z` for digits above 9 and a `-` prefix for negative signed
values. It writes no radix prefix or padding. It allocates an owned `Text`
in time proportional to the digit count, and traps on allocation refusal
or a radix outside `2..=36`.

### Integer byte encoding

`to_le_bytes()` and `to_be_bytes()` return the integer's bits in little-
or big-endian order, independent of the host byte order. The result is
an owned `Array[u8, N]` where `N` is the integer width in bytes. Signed
values use two's complement. Each call evaluates its receiver once,
takes constant time and allocates no heap storage. For wire formats use
a fixed-width type rather than the target-sized `int` or `uint`.

```vero
var packet = Bytes.new()
packet.extend(u16.from(258).to_be_bytes())?
assert(packet.span() == b"\x01\x02")
```

### Endian byte reads

`Span[u8]` provides these read-only methods. Each takes `offset: int`
in bytes.

| Traps on invalid bounds | Returns a typed bounds error | Value type |
|---|---|---|
| `read_u16_be`, `read_u16_le` | `try_read_u16_be`, `try_read_u16_le` | `u16` |
| `read_u32_be`, `read_u32_le` | `try_read_u32_be`, `try_read_u32_le` | `u32` |
| `read_u64_be`, `read_u64_le` | `try_read_u64_be`, `try_read_u64_le` | `u64` |

As with `slice` and `try_slice`, the plain form returns the value and
the `try_` form returns `ValueType ! SliceError`. A read of width `W`
bytes requires `0 <= offset <= self.len() - W`, checked before accessing
any bytes. The methods decode big-endian (`be`) or little-endian (`le`)
independently of host byte order. They support unaligned offsets, take
constant time, allocate nothing, and return an independent scalar.
These reads are compiler intrinsics on the builtin `Span[u8]` type, not
library functions: the constant-time/no-allocation guarantee and the
trap-before-access bounds rule are part of their lowering, so they stay
intrinsic rather than moving to pure Vero.

`Text.from(s: Str) -> Text` copies runtime-backed text into an
independent owner and traps on allocation refusal.
The prelude function `text[T: Display](value: T) -> Text ! AllocationError`
renders once into an independent owner, with no separator or newline.
For a `Str` this copies the bytes. For a named format or
`text(f"{city}: {left} left")?` it renders the captured fields directly
into the result builder. Refusal drops the partial output and leaves the
input with its caller. A custom display can still perform its own effects.
`Text.clone()` retains the same immutable backing storage in O(1).
Converting an arbitrary `Str` to owned `Text` may allocate and copy.
A text substring can retain a larger backing allocation.
`compact()` acquires the text and returns compact storage, copying
only if needed. `try_into_bytes()` acquires the text, reusing uniquely
owned compatible storage when possible. If copying is required and
allocation is refused, it returns the original `Text` with the error.

Both `Str` and `Text` provide these operations returning owned text:

```vero
fn to_ascii_lowercase(self) -> Text
fn to_ascii_uppercase(self) -> Text
fn replace(self, from: Str, to: Str) -> Text
```

Case conversion changes only ASCII letters. `replace` substitutes `to`
for non-overlapping matches of `from` from left to right. An empty `from`
inserts `to` at every UTF-8 scalar boundary, including both ends.

`TextBuilder` owns a growable UTF-8 buffer.

```vero
fn new(capacity: int = 0) -> TextBuilder
fn try_new(capacity: int) -> TextBuilder ! AllocationError
fn len(self) -> int
fn is_empty(self) -> bool
fn capacity(self) -> int
fn reserve(mut self, additional: int) -> void
fn try_reserve(mut self, additional: int) -> void ! AllocationError
fn clear(mut self) -> void
fn append(mut self, text: Str) -> void
fn try_append(mut self, text: Str) -> void ! AllocationError
fn str(self) -> Str from self
fn finish(take self) -> Text

impl TextSink for TextBuilder {
    type Error = AllocationError
    fn write_str(mut self, text: Str) -> void ! AllocationError
}
```

`new()` starts empty without allocating. `len` and `capacity` count bytes.
`clear` resets the length to zero without releasing capacity.
`new(capacity: n)` makes room for at least `n` bytes; `reserve` makes room for `additional`
bytes beyond the current length. Negative counts always trap. On overflow
or allocation refusal, the plain operations trap and `try_new`
and `try_reserve` return `AllocationError.Refused` without changing an
existing builder.

`append` copies the supplied text into the builder without consuming the
source. It traps on allocation refusal. `try_append` and `write_str`
leave the builder unchanged when the offered fragment cannot be appended.
A fallible formatting operation can leave earlier fragments in place.
`str` borrows the current contents. `finish` transfers the buffer in
O(1) without allocating.

`text.try_build(f: (mut TextBuilder) -> void ! AllocationError) -> Text ! AllocationError`
calls `f` once with exclusive access to an empty builder. It finishes the
builder on success or discards it and propagates the error on failure.

### Presentation

```vero
pub trait TextSink {
    type Error: Storable
    fn write_str(mut self, text: Str) -> void ! Self.Error
}
```

A sink accepts validated UTF-8 and has scoped access to each offered
fragment. `TextSink.Error` is an independent storage-eligible type and
carries no scoped dependency on the sink. `Debug.debug` and
`Display.display` can therefore forward `sink.write_str(...)?` unchanged
while streaming fragments in order. The [standard formatting adapters](#stdfmt)
use the same contract. Formatting has no implicit flush.

Use `TextSink` when a helper only emits text. It needs no I/O import
and forwards the destination's error without wrapping it:

```vero
import std.io.stdout

fn balance[S: TextSink](mut out: S, cents: i64) -> ! S.Error {
    print(f"balance: {cents} cents", to: mut out)?
}

fn main() {
    var saved = TextBuilder.new()
    balance(mut saved, 775)?
    assert(saved.str() == "balance: 775 cents\n")
    balance(stdout(), 775)?
}
```

Output:

```text
balance: 775 cents
```

`Stdout`, `Stderr`, `File` and `TcpStream` implement both `TextSink` and
`Write` with `IoError`. On these outputs, `write_str(text)` writes the
same bytes as `write_all(text.bytes())`. A user-defined `Write` need not
implement `TextSink`, and a text builder need not accept arbitrary bytes.

### Printing

Use `print(value)?` for stdout or `print(value, to: mut out)?` for a
text sink or byte writer. Stdout reports `IoError`. A supplied destination
reports its `TextSink.Error` if that implementation is visible at the call,
otherwise its `Write.Error`. A generic `W: Write` therefore always receives
bytes, even when a caller supplies a type that also implements `TextSink`.
Use `text.try_build(|mut b| print(value, to: mut b))` to keep an owned
line and handle allocation failure. Even an empty print returns a checked
result. This is one built-in operation. Ordinary parameter
defaults cannot yet supply a mutable writer with its own error type.

Values implement `Display`. The named options `sep:` and `end:` default
to a space and LF. An empty pack writes just the terminator. Arguments,
including the exclusive destination loan, are prepared in written order.
Values render left to right. The first sink failure stops rendering and
preserves earlier accepted output.
can report `IoError.Write` rather than terminating by signal.

A format literal is one argument. `print(f"total: {count}")?` writes
the same line as `print("total:", count)?`. Use
`print(f"total: {count}", to: mut out)?` for a supplied writer and
`end: ""` to omit the newline. Direct literals [stream their fields](spec/07-numerics-and-text.md#io-and-formatting)
without building owned text. Printing does not flush a buffered writer;
its owner must check completion separately.

## `std.fmt`

```vero
import std.fmt

print(fmt.align(83, 5, .Right), fmt.align(fmt.radix(255, 16), 4, .Left, fill: b'.'), fmt.fixed(1.375, 2))?
# Writes "   83 ff.. 1.38\n".
```

The adapters implement `Display`. Construction prepares the arguments and
checks the bounds below; rendering starts only when `display` runs. With
standard inputs, the adapters use fixed scratch space and no heap allocation
of their own. They propagate the first sink error without retrying, writing
later fragments or flushing. The sink can retain an accepted prefix.

```vero
pub trait Width { fn display_width(self) -> int }
pub enum Alignment { Left, Right }
fn align[T: Copy + Width + Display](item: T, width: int, side: Alignment, fill: u8 = b' ') -> Aligned[T] from value item
```

Width is a minimum in UTF-8 **bytes**, not scalars or terminal columns.
Right alignment pads before the item, left alignment after it. Neither
truncates. The default fill is ASCII space. Negative widths and non-ASCII
fill bytes trap. Padding streams in blocks of up to 32 bytes even at
`int.max` width. A refusal during leading padding skips the item's own
`display` call.

All built-in integers, `Str`, `Radix`, `Fixed` and `Aligned` support
alignment. `Aligned` copies the item, retaining its backing dependencies.
For owned text pass `text.str()`. A custom `Width` implementation must
report the byte length of the complete display without emitting it, capped
at `int.max`. Alignment measures the item before calling `display` once.
For a directly aligned `Fixed`, measurement and output share one conversion
of the rounded digits. Trailing zeros and padding need no growing buffer.

```vero
pub trait Integer { fn sign_magnitude(self) -> (bool, u64) }
fn radix[T: Integer](value: T, base: int) -> Radix

pub trait Float { fn as_f64(self) -> f64 }
fn fixed[T: Float](value: T, decimals: int) -> Fixed
```

All built-in integers supply `(negative, magnitude)`, including signed
minima. `radix` traps outside `2..=36` and writes lowercase digits without
a prefix, with a leading `-` for negative values.

`fixed` accepts `f32` and `f64`. It rounds the exact binary value to the
requested number of decimal places, nearest with ties to even. It preserves
the sign of zero, omits the point at zero places, and streams trailing zeros
as needed. Negative precision traps. Non-finite values render as `NaN`,
`inf` or `-inf` regardless of precision.

## `std.json`

```vero
@derive(Debug)
pub enum JsonError { Argument, Syntax(int), Depth(int), Nodes(int), @from Allocation(AllocationError) }

fn validate(input: Str, max_depth: int = 64) -> void ! JsonError
fn parse(input: Str, max_depth: int = 64, max_nodes: int = 65536) -> Document ! JsonError from input
```

Validate one complete [JSON text](https://www.rfc-editor.org/rfc/rfc8259),
including scalar roots, without building a value tree. Only space, tab, LF,
and CR count as whitespace. A leading BOM is not skipped. Numbers are
checked against the JSON grammar, not converted to a machine number, so
large integers and exponents do not overflow validation. Object names may
repeat; callers that interpret objects choose their own duplicate-name policy.
Strings must represent Unicode scalar values: paired UTF-16 escapes are
accepted, but isolated surrogate escapes are rejected.

`Syntax(offset)` gives a zero-based UTF-8 byte offset, including
`input.len()` when a byte is required at EOF. An escaped low surrogate
without a preceding high surrogate reports its backslash; a syntactically
valid non-low escape after a high surrogate reports the second backslash.
`Depth(offset)` identifies the opening bracket or brace that would exceed
the limit. A root container counts as one, even when empty. The limit can
be set from 0 through 64; zero permits only scalars. Other limits return
`Argument` before parsing.

Validation borrows the input through the call, scans in linear time, and uses
a fixed 64-entry stack without heap allocation. It returns no view or decoded
text. File reading and UTF-8 decoding are separate operations.

`parse` uses the same syntax rules and owns a flat index, not a copy of the
input. The node limit counts each value (including containers) and each
object key. A nonnegative limit can override the default; `Nodes(offset)`
identifies the first node over the limit at its starting byte. A negative
limit returns `Argument`. Allocation refusal returns `Allocation` and drops
any partial index. Parsing takes linear time with index space proportional
to the accepted node count and a fixed container stack.

```vero
pub enum Kind { Null, Bool, Number, String, Array, Object }

# Document
fn root(self) -> Value from self

# Value
fn kind(self) -> Kind
fn offset(self) -> int
fn raw(self) -> Str from value self
fn boolean(self) -> bool?
fn string_view(self) -> Str? from value self
fn decode_string(self) -> Text? ! JsonError
fn items(self) -> Items? from value self
fn members(self) -> Members? from value self

# Items, Members
fn Items.next(mut self) -> Value? from value self
fn Members.next(mut self) -> (Value, Value)? from value self
```

`offset` is the start of the value in UTF-8 bytes. `raw` is its original
spelling, including string quotes and whitespace inside containers. Convert
numbers from `raw()` with a caller-selected numeric parser when needed,
for example `f64.parse(value.raw())` after checking `value.kind() == .Number`.
`boolean`, `items`, and `members` return `None` on a different kind.
`string_view` lends the unquoted contents of an unescaped string and returns
`None` otherwise. `decode_string` returns owned, unquoted text for either
string form; it decodes escapes and can report allocation refusal. A
non-string returns `None`.

`Items` implements `EachStream[Value]`; `Members` implements
`EachStream[(Value, Value)]`. A `for item in mut cursor` loop and explicit
`next()` calls advance the same cursor. Breaking leaves it just past the
item that was visited.

Cursors advance in source order in constant time per item or member, skipping
each indexed subtree without rescanning it. Member visits return the string
key and value; repeated names remain visible. Once exhausted, a cursor stays
at EOF. Advancing changes only the position. Results may coexist across
steps of these pull cursors, unlike a visit into a refillable buffer.
Keep the document and source live while reading their dependent views; copy or
decode the pieces that must outlive them.

### Reading a closed set of object fields

```vero
pub enum FieldsError { NotObject(int), Unknown(int), Duplicate(int), Schema(int), @from Json(JsonError) }
fn Value.fields[K: Copy, const N: int](self, take schema: Array[(Str, K), N]) -> Fields[K, N] ! FieldsError from (self, schema)
# Schema[K: Copy, const N: int]
fn Schema.new(take entries: Array[(Str, K), N]) -> Schema[K, N] ! FieldsError from entries
fn Value.fields_with[K: Copy, const N: int](self, index: Schema[K, N]) -> Fields[K, N] ! FieldsError from (self, value index)
# Fields[K, N] implements EachStream[(K, Value), FieldsError].
```

`fields` accepts wire names paired with caller-chosen tags. For example, a
patch reader can use the same field to distinguish an absent title from an
explicit `null` without allocating a table of object members:

```vero
var fields = object.fields([("title", Key.Title), ("labels", Key.Labels)])?
for pair in mut fields {
    let (key, value) = pair
    match key {
        .Title => { title = if value.kind() == .Null { .Clear } else { .Replace(read_text(value)?) } },
        .Labels => { labels = if value.kind() == .Null { .Clear } else { .Replace(read_labels(value)?) } },
    }
}?
```

A slot initialized to `.Keep` remains untouched when its name is absent.
A required-field reader instead checks its typed output slots after exhausting
`fields`. The schema declares **allowed** names, not required names. Tags need
not be distinct: duplicate detection compares decoded UTF-8 names exactly,
without case folding or Unicode normalization.

`fields` first rejects a non-object with `NotObject(value.offset())`, then
builds an index. Repeated names in the *schema* return `Schema(i)`, the
zero-based index of the first repeated declaration. To validate and index
names once for many objects, use `let index = json.Schema.new(entries)?`
and `var fields = object.fields_with(index)?`. Each cursor copies the
index and starts with independent seen flags. The index and cursors retain
the backing dependencies of the `Str` names and any dependent tags. Neither
constructor inspects the object's members.

Traversal follows source order. An unlisted name returns `Unknown(offset)`;
revisiting a name returns `Duplicate(offset)`. Both offsets point to the
opening quote in the input. The cursor does not advance on either error or
on a key decoding failure. It advances before visiting an accepted field,
so a caller can break and resume without seeing that field again. A break
does **not** certify the rest of the object. A caller's value-conversion
error therefore need not lose to a later duplicate; JSON *syntax* errors
are still reported earlier by `parse`.

Indexing uses O(`N`) inline space, no heap allocation and one hash per
name. With well-distributed hashes, construction takes linear time in the
number of entries and name bytes. Lookup hashes the member name and checks
only its bucket. Collisions can require up to `N` name comparisons per
lookup and quadratic comparisons during construction. `fields_with` takes
O(`N`) time without rehashing or revalidating the schema. Unescaped keys
are borrowed directly. Each attempted visit to an escaped key decodes it
once into temporary owned text; allocation refusal returns `FieldsError.Json`.

### Writing a JSON string

```vero
fn write_string[S: TextSink](mut sink: S, input: Str) -> void ! S.Error
fn quote(input: Str) -> Text ! AllocationError
```

Both produce one JSON string literal, including its quotes. They escape
`"`, `\`, and the five controls with short JSON escapes; other bytes below
0x20 become lowercase `\u00xx`. Slash and all other Unicode scalars are
preserved. This is JSON escaping, not HTML or shell escaping.

`write_string` takes linear time and needs no growing buffer of its own.
It stops at the first sink error; bytes already accepted by the sink remain
written. Use it to write a key or value into a larger document. `quote`
writes to a new builder and returns the finished text or an allocation
error, never a partial result.

### Streaming JSON output

```vero
pub enum WriteError[E] { State, Depth, NonFinite, Sink(E) }

# json.Writer[S] for S: TextSink + Storable
fn new(take sink: S) -> Self
fn null(mut self) -> ! WriteError[S.Error]
fn boolean(mut self, v: bool) -> ! WriteError[S.Error]
fn integer(mut self, v: int) -> ! WriteError[S.Error]
fn float(mut self, v: f64) -> ! WriteError[S.Error]
fn str(mut self, v: Str) -> ! WriteError[S.Error]
fn begin_array(mut self) -> ! WriteError[S.Error]
fn end_array(mut self) -> ! WriteError[S.Error]
fn begin_object(mut self) -> ! WriteError[S.Error]
fn key(mut self, name: Str) -> ! WriteError[S.Error]
fn end_object(mut self) -> ! WriteError[S.Error]
fn finish(take self) -> S ! WriteError[S.Error]
fn into_inner(take self) -> S
```

```vero
var out = json.Writer.new(TextBuilder.new())
out.begin_object()?
out.key("name")?
out.str(name)?
out.end_object()?
let text = (take out).finish()?.finish()
```

The writer owns the sink and emits one compact JSON text. It inserts
commas and colons, escapes keys and strings as `write_string` does, and
streams numbers through `Display`. Use `boolean` and `integer` because
`bool` and `int` are reserved type names. The writer keeps an inline stack
of up to 64 containers. It neither builds a tree nor allocates a growing
buffer. The sink may allocate or buffer output.

Supply a key before each object value. A misplaced token, mismatched close
or second root returns `State`; excess nesting returns `Depth` and a NaN
or infinity returns `NonFinite`. These mistakes emit nothing for that call
and can be corrected. A sink failure returns `Sink(e)` and may leave a
partial token. No further output is accepted. `finish` returns the sink
only for a complete document; otherwise it drops the sink and returns
`State`. Use `into_inner` instead to recover the sink without checking
completion, including after failure. Neither operation flushes the sink.

## `std.io`

```vero
pub enum IoError {
    Argument, Open, Read, TooLarge, Write, Cancelled, InvalidPath, Close,
    InvalidUtf8, Timeout, Sync, NotFound, PermissionDenied, AlreadyExists,
    BrokenPipe, TimedOut, InvalidInput, UnexpectedEof, Allocation, Flush
}

pub trait Read {
    type Error: Storable
    fn read(mut self, mut buf: MutSpan[u8]) -> int ! Self.Error
}

pub enum ReadExactError[E] { UnexpectedEof, Read(E) }
fn read_exact[R: Read](mut reader: R, mut buf: MutSpan[u8]) -> ! ReadExactError[R.Error]

pub trait Write {
    type Error: Storable
    fn write_all(mut self, input: Span[u8]) -> void ! Self.Error
}

pub trait Output: Write {
    fn flush(mut self) -> void ! Self.Error
}

pub trait ProgressWrite {
    type Error: Storable
    fn write_some(mut self, input: Span[u8]) -> (int, Result[void, Self.Error])
    fn write_progress(mut self, bytes: Span[u8]) -> int ! Self.Error
}
```

`Read` fills an initialized byte buffer and reports a count in
`0..=buf.len()`. A short read is not an error. Zero on a nonempty offer
means EOF. The suffix beyond the count stays untouched. `File`, `Stdin`
and `TcpStream` implement `Read` with `Error = IoError`. Use the same
`reader.read(mut buf)` call on a concrete reader or a generic `R: Read`.
Implement `Read` on other sources to use `read_exact` and
[`buffer.Reader`](#stdbuffer).

`read_exact` retries positive short reads on the unfilled suffix. It
skips empty requests, traps on invalid counts and returns `UnexpectedEof`
if zero arrives too soon. Other failures return `Read(e)` with the original
reader error. For example, `Read(IoError.UnexpectedEof)` came from the
source rather than a zero count. The operation allocates no temporary
buffer and does not undo earlier reads. A prefix can already be in
`buf` when the operation fails.

Use the same call on a file, a socket or a buffered reader:

```vero
import std.io.{Read, ReadExactError, read_exact}

pub fn frame[R: Read](mut input: R) -> Array[u8, 2] ! ReadExactError[R.Error] {
    var bytes: Array[u8, 2] = [0; 2]
    read_exact(mut input, mut bytes)?
    bytes
}
```

File constructors, `File.seek`, whole-file reads and non-atomic writes,
metadata queries, directory opens and changes, `fs.rename`, nonblocking
socket transfers and child stdin writes report recognized OS failures as
`NotFound`, `PermissionDenied`, `AlreadyExists`, `BrokenPipe`, `TimedOut`,
`InvalidInput` or `UnexpectedEof`. Unclassified errors retain the operation
category (`Open`, `Read` or `Write`).
`TimedOut` denotes an OS timeout, distinct from the command deadline
`Timeout`. `Allocation` reports recoverable allocation refusal, for example
when growing a child output capture. `Flush` is available to buffered
implementations; unbuffered standard outputs retain their `Write` errors.

Blocking filesystem operations (open, read, write, flush, sync, metadata,
and directory calls) run synchronously and are not cancellation-aware.
Scope cancellation and deadlines do not interrupt them. For example,
reading a FIFO with no writer can block until the operation completes or
fails.

`Write.Error` and `ProgressWrite.Error` are independent storage-eligible
types (carrying no scoped view dependency on the writer), so a `Write`
can supply the error type for the `TextSink` used by `print` and
`ProgressWrite` can store its error in `ProgressError.Write`.
`write_all` accepts the whole request on success. Failure may leave
some or all of the input accepted. Input loans end with the call,
including on failure. `flush` advances buffered output to the
writer's declared completion boundary. A durability operation has
its own explicit contract.

### Exact write progress

`write_some` returns the length of the contiguous prefix accepted from
this offer, on either outcome. Success can be short. Draining previous
buffered output adds nothing to the count. Acceptance may mean buffering.
The count must be in `0..=input.len()`.

`write_progress` defaults to one `write_some` call. It returns the
accepted count on success and propagates the writer error on failure.
A successful count is in `0..=bytes.len()`.
On either outcome a prefix may already have been accepted. Use
`write_some` to recover the prefix length on failure.

```vero
@derive(Debug)
pub enum ProgressError[E] { NoProgress, Write(E) }

fn write_all_progress[W: ProgressWrite](mut w: W, bytes: Span[u8]) -> int ! (ProgressError[W.Error], int)
```

`ProgressError[E]` implements `Debug` when `E: Debug`.
`write_all_progress` skips empty offers and retries the remaining suffix
after positive short success. It traps on an out-of-range count before
using it as a position. It returns the total accepted byte count on
success. On a sink error it fails with `(.Write(err), accepted_prefix)`,
including any bytes accepted in the failed offer, even if that offer
was fully accepted. Zero progress on a nonempty successful offer fails
with `(.NoProgress, accepted_prefix)`.
No flush or rollback occurs. When retry is supported, resume with
the unaccepted suffix and the writer's actual state. The [retry loop](../stdlib/io.vro)
calls `write_some` once per round without copying or allocating.

If the caller only needs to know what remains, keep a byte cursor. This
[helper](../tests/io.rs) advances it **before** propagating the error:

```vero
import std.io.{ProgressWrite, ProgressError, write_all_progress}

pub fn drain[W: ProgressWrite](mut sink: W, mut pending: Span[u8]) -> ! ProgressError[W.Error] {
    let n = write_all_progress(mut sink, pending) catch (error, accepted) => {
        pending = pending.slice(accepted..)
        fail error
    }
    pending = pending.slice(n..)
}
```

After a recoverable error, call `drain(mut sink, mut pending)` again with
the same writer. The suffix can start inside a UTF-8 character, so keep
it as bytes. If the writer accepted everything and reported an error,
`pending` is empty. Handle the error; do not send the message again.

### Line sources

```vero
trait LineSource {
    fn next(mut self) -> Str? ! IoError from self
}
```

A successful step returns `Some(line)` or `None` at EOF. The line can
borrow the cursor; finish using it before advancing. A source defines
its own recovery position after an error. File and stdin cursors
implement both `LineSource` and `EachStream[Str, IoError]`, sharing one
position across pull and visit calls. A visitor alone cannot implement
a resumable pull step.

### Standard streams

```vero
fn stdin() -> Stdin
fn stdout() -> Stdout
fn stderr() -> Stderr

# Stdin methods
fn read(mut self, mut buf: MutSpan[u8]) -> int ! IoError
fn lines(take self, limit: uint? = None, crlf: bool = false) -> opaque EachStream[Str, IoError]
```

Use `for line? in stdin().lines() { ... }` to propagate read errors.
`lines` consumes the input handle. To pause or recover, bind
`var cursor = stdin().lines()` and call `cursor.next()` directly.
The cursor has the same pull and visit operations as a file cursor.

These handles refer to the existing process streams; dropping them does
not close the descriptors. Reads and line traversal have the same
prefix, EOF, UTF-8, and read-ahead behavior as `File`. All `Stdin` handles
read from the same descriptor: avoid other reads while a line cursor is
holding unread buffered input. Standard stream I/O can block the calling
worker; it does not park a fiber or report scope cancellation.

`Stdout` and `Stderr` implement `TextSink`, `Write` and `Output` with
`IoError` as their error type. As with `print`, writes go directly to the OS
and retry interrupts. They may report `IoError.Write` after accepting a
prefix. `flush` succeeds without further I/O because there is no Vero
buffer; it does not imply delivery or durability. Use [`std.buffer.Writer`](#stdbuffer) to batch small writes.

## `std.query`

Both queries accept a [line source](#line-sources). Use `find` to stop
at the first match and `max_by` to rank the whole remaining input.

```vero
fn find[S: LineSource](mut input: S, matches: (Str) -> bool) -> Str? ! IoError from input
```

`find` tests each line once in input order. It returns `None` at EOF and
forwards the first read error. A match borrows the cursor; the next
read starts immediately after it, including any buffered lines. Save
only what you need across that read. Here the first line needs a copy,
but the second does not:

```vero
import std.io.stdin
import std.query.find

fn warning(line: Str) -> bool { line.starts_with("WARN ") }

fn main() {
    var input = stdin().lines()
    let Some(line) = find(mut input, warning)? else { return }
    let first = Text.from(line)
    let Some(second) = find(mut input, warning)? else { return }
    print(first.str())?
    print(second)?
}
```

`Text.from` traps on allocation failure. Save `line.len()` instead if you
only need the size. Bind the cursor before keeping a match: a temporary
like `stdin().lines()` lasts only through the full expression. Unlike
the [visit helper](spec/05-generics-and-traits.md#traversal-helpers)
`input.find(pred, visit_match)`, this query uses `next()` to borrow
from the cursor. The predicate cannot save its argument.

```vero
enum QueryError { Read(IoError), Save(AllocationError) }

fn max_by[S: LineSource](mut input: S, key: (Str) -> int,
    where: (Str) -> bool = |_| true) -> Text? ! QueryError
```

Print the first longest warning by byte length, only after a successful
scan. Omit `where:` to consider every line.

```vero
import std.io.stdin
import std.query.max_by

fn main() {
    let best = max_by(stdin().lines(), |line| line.len(), where: |line| line.starts_with("WARN "))?
    if let Some(line) = best { print(line.str())? }
}
```

To keep the cursor after an error, bind `var input = stdin().lines()`
and pass `mut input`. On this cursor, `Read(.InvalidUtf8)` consumes one
malformed record. Calling `max_by` again ranks only the remaining input.
To skip bad records **without losing the earlier winner**, keep the
winner outside the call to `next()` and continue only on `.InvalidUtf8`.
Stop on `.TooLarge` or `.Read`: either would repeat indefinitely.
A generic `LineSource` need not advance on any error, even `.InvalidUtf8`.

The predicate runs once per line, then the key once per match. The
first match wins even with a negative score or an empty line. Only a
strict improvement replaces it. `None` means no match. The query reuses
a builder, copying each winner before the next read. Returned text
doesn't borrow the source.

`Read` forwards a source failure; see [file cursor recovery](#stdfs).
`Save` means the source delivered the line but the builder couldn't
keep it. The query stops without reading again. Neither failure returns
a partial winner or rewinds the cursor.

## `std.buffer`

### Reader

```vero
# Reader[R] for R: Read + Storable
fn new(take inner: R, capacity: int) -> Self ! AllocationError
fn new_recover(take inner: R, capacity: int) -> Self ! (AllocationError, R)
fn read(mut self, mut buf: MutSpan[u8]) -> int ! R.Error
fn read_line(mut self, mut buf: MutSpan[u8]) -> int ! R.Error
fn into_inner(take self) -> R
```

`Reader` owns its input and an initialized byte buffer. It implements
`Read` with the inner error type. Construction traps on negative capacity;
on allocation refusal `new` drops the input and reports `AllocationError`.
`new_recover` returns the original reader with the error. The wrapper
never allocates after construction. `read` serves
buffered bytes first. When empty it can read directly into an offer at
least as large as the buffer. A zero capacity disables read-ahead.

`read_line` copies raw bytes through LF inclusive, up to EOF or until the
caller buffer fills, whichever comes first. It does not decode UTF-8 or
strip CR. Continue a long line with another call. Both operations return
zero for an empty offer without reading. With nonempty storage zero means
EOF. If a refill fails before any bytes are copied, `read_line` returns
the error immediately. After copying a prefix it returns the byte count
instead. The next nonempty `read` or `read_line` reports that error once,
without touching the destination or reading more input. Empty requests
leave it pending. Further reads depend on the inner reader’s recovery
contract. `into_inner` discards unread buffered bytes and any pending
error, leaving the input at its read-ahead position.

### Writer

[Writer](../stdlib/buffer.vro) owns a storage-eligible `W: Write` and a
fixed-capacity byte buffer. It implements `Write` and `TextSink` with
`Error = W.Error`; `write_str` forwards UTF-8 bytes to `write_all`.
When `W: Output`, it also implements `Output`. When `W: ProgressWrite`,
it also implements `ProgressWrite`; progress-aware `write_some` drains
pending bytes through the inner writer and retains only an unaccepted
suffix on failure.

For command output, `buffer.stdout(capacity: int = 8192)` returns
`Writer[Stdout] ! AllocationError`. It obtains the process handle itself,
so there is no caller-owned writer to return on refusal. Each call creates
a separate buffer. Flush it before switching to direct output.

```vero
import std.buffer
import std.io.Output

fn main() {
    var out = buffer.stdout()?
    print("first", to: mut out)?
    print("second", to: mut out)?
    out.flush()?
}
```

Output:

```text
first
second
```

- `Writer.new(take inner, capacity)` reserves space once, in
  bytes. Negative capacity traps. Zero passes nonempty writes straight
  through. On refusal `new` drops the writer and reports `AllocationError`.
  `new_recover` returns `(AllocationError, W)` with the original writer.
- `write_all` ignores empty input. If the next offer will not fit, it
  drains pending bytes first. It sends offers at least as large as the
  capacity directly to the inner writer and copies smaller ones into
  the buffer. The buffer never grows. Success can mean buffered acceptance,
  so a later operation may report an earlier write's failure.
- `ProgressWrite.write_some` also buffers an offer that fits, and returns
  its byte count as accepted. Otherwise it drains pending bytes through
  `write_all_progress`. Short writes advance a view of the buffer.
  A complete drain clears it; a stopped drain moves the remaining suffix
  to the front at most once.
  The returned count covers only the current offer; draining previously
  buffered bytes adds nothing to it. If the inner writer fails during a
  drain, the wrapper retains the unaccepted buffered suffix and returns
  `(0, Err)` for the new offer. An inner call that succeeds with zero
  progress similarly returns `(0, Ok(()))` without discarding pending
  bytes, which `write_all_progress` reports as `.NoProgress`.
- `flush()` drains the buffer and then calls the inner output's `flush()`.
  Flush before waiting for a peer that needs this output. Other handles,
  including stderr, are not synchronized with this buffer.
- `into_inner(take self) -> W ! (W.Error, W)` drains this layer only,
  returning the inner writer on either outcome. It does not flush the
  inner writer, sync a file or close it. `discard(take self) -> W` returns
  the writer without sending pending bytes. Dropping the wrapper discards
  pending bytes and drops the inner writer normally; it never tries to
  write or flush them.

A failed `Write.write_all` drain discards the offered buffer, including
any unaccepted suffix. It does not forward a waiting new offer or call
the inner `flush`. The inner writer may have accepted an unknown prefix.
The wrapper never retries those bytes, and continuing cannot restore a
contiguous stream. Use [exact write progress](#exact-write-progress)
when recovery depends on the prefix length; on `Writer[W]` this requires
`W: ProgressWrite` and preserves the unaccepted suffix as described above.

## `std.fs`

### Files

```vero
pub enum SeekFrom { Start(int), Current(int), End(int) }
fn seek(mut self, pos: SeekFrom) -> int ! IoError
fn open(path: Str) -> File ! IoError
fn create_new(path: Str) -> File ! IoError
fn create(path: Str) -> File ! IoError
fn open_append(path: Str) -> File ! IoError
fn sync_all(mut self) -> void ! IoError
fn read(mut self, mut buf: MutSpan[u8]) -> int ! IoError
fn lines(mut self, limit: uint? = None, crlf: bool = false) -> opaque EachStream[Str, IoError] from self
fn close(mut self) -> void ! IoError

impl Write for File {
    type Error = IoError
    fn write_all(mut self, input: Span[u8]) -> void ! IoError
}

impl TextSink for File {
    type Error = IoError
    fn write_str(mut self, text: Str) -> void ! IoError
}

impl Output for File {
    fn flush(mut self) -> void ! IoError
}
```

`File.open` opens a read-mode file. `read` initializes no new
slots. It fills a prefix of an initialized buffer and leaves the
remainder untouched. A zero count on a nonempty offer means EOF.
An empty offer performs no I/O.

`File.open` reports `NotFound` for a missing file and `PermissionDenied`
when the host denies access. `File.create_new` opens
for writing only if it can create the file exclusively. An existing path
returns `AlreadyExists` without truncation.

Import `SeekFrom` from `std.fs`. `seek` changes the byte
position relative to the beginning, current position or end and returns the
new absolute position. A negative `Start`, a negative resulting position or
a closed handle gives `InvalidInput`. Seeking past EOF does not extend a
file by itself. Seeking does not disable OS append mode.

`File.create` opens a write-mode file, creating it if absent and truncating
it if present. `File.open_append` also opens for writing and creates the
file if absent, but never truncates it. On a regular file it requests OS
append mode: each underlying write starts at the then-current end, not at
an offset saved when the handle opened. `write_all` can issue more than
one write. Other writers can interleave, and a failure can leave an accepted
prefix. This is not an atomic record or a crash-durability guarantee.
Use `File.open` separately to read back the file.

Empty paths and paths containing NUL return `IoError.InvalidPath`;
unclassified open failures return `IoError.Open`. Reads and writes that require
a different mode report `IoError.Read` and `IoError.Write`, respectively.
`File` has no Vero write buffer. Its `flush` on a writable file
reaches the same OS acceptance boundary as a successful `write_all`.
Neither `flush` nor `close` requests storage synchronization.

`file.sync_all()` on a live writable file makes a blocking POSIX `fsync`
request for that file's data and metadata. It returns when the host reports
completion or failure; it does not close the file. A closed or read-only
handle, or a host refusal, returns `IoError.Sync`. Failure does not roll
back accepted writes. Do not blindly repeat an append if sync fails.

Syncing a file does not sync its parent directory after creation or rename.
The filesystem and device determine what survives power loss. On macOS this
operation requests `fsync`, not `F_FULLFSYNC`.

`lines` lends a buffered line cursor with exclusive access to the file.
It may read ahead and validates UTF-8. Only LF ends a record and is
omitted. By default CR is data, even immediately before LF. Use
`file.lines(crlf: true)` or `stdin().lines(crlf: true)` to remove one CR
immediately before LF, as `Str.lines(crlf: true)` does. A bare CR at EOF remains data.
Both file and standard input cursors expose `next(mut self) -> Str? ! IoError`
in addition to `EachStream`. A successful read gives `Some(line)` (even
for an empty line) or `None` at EOF. Finish using a borrowed line before
advancing or dropping the cursor. A visitor can only use it during the
visit.

There is no preset line limit. For untrusted input, set a byte budget
such as `stdin().lines(limit: 65536)`. It counts bytes before LF or
through EOF for an unterminated record. The budget counts the CR even
when `crlf: true` removes it from the result. Exactly the limit is allowed;
`limit: 0` permits only empty lines. If a line exceeds the limit, the cursor reads at most one byte
beyond it and reports `IoError.TooLarge` on this and later traversals
without reading further. It does not scan for the next line.

Read failure or allocation refusal while refilling returns `IoError.Read`.
Later attempts return the same error without reading.
A malformed line within the byte limit returns `IoError.InvalidUtf8` and
consumes that line without visiting it. Effects from earlier visits remain.
A later traversal of the same cursor resumes with the next line, or reaches
EOF if there is none. An overlong line returns `IoError.TooLarge` even if it also
contains invalid UTF-8.

A `for line in mut file.lines() { ... }` returns `void ! IoError`
for explicit propagation or recovery. Unread buffered bytes remain with
the live cursor between traversals. Dropping the cursor
discards unread buffered bytes and leaves the file at the position reached
by read-ahead. For exact byte resumption, keep the cursor for subsequent
traversals or use `File.read` directly.

`close` relinquishes the underlying handle and leaves the `File`
closed on either outcome. Closing an already closed file succeeds.
Read, write, and flush operations on a closed file report `IoError`. `Drop` silently
performs best-effort OS close on any remaining handle without
suspending. Call `file.close()?` when the caller needs to observe
close errors, including any flush error the close operation reports.

```vero
fn read(path: Str, max_bytes: int = 67108864) -> Text ! IoError
fn read_bytes(path: Str, max_bytes: int = 67108864) -> Bytes ! IoError
```

Import `std.fs` and call `fs.read(path)` for text or `fs.read_bytes(path)`
for bytes. `read` is a reserved access keyword, so call it through the module
rather than importing it as a bare name.

Both read an entire file into owned storage with a default limit of 64 MiB.
Pass the limit positionally or as `max_bytes: limit`. Invalid paths and
negative limits are rejected before opening. Exactly the limit is allowed,
with at most one additional byte read to detect excess (`IoError.TooLarge`).
`read` validates the complete input as UTF-8 before returning `Text`,
without copying to another byte buffer. It preserves the input bytes,
including any BOM or line endings. Invalid UTF-8 returns
`IoError.InvalidUtf8`. `read_bytes` returns the raw bytes without validation.
Failure drops partial storage and releases the file.

File operations are synchronous and can block the calling worker.

### Filesystem operations

```vero
fn write(path: Str, text: Str) -> void ! IoError
fn write_bytes(path: Str, data: Span[u8]) -> void ! IoError
fn write_atomic(path: Str, text: Str) -> void ! IoError
fn write_bytes_atomic(path: Str, data: Span[u8]) -> void ! IoError
fn exists(path: Str) -> bool
fn is_file(path: Str) -> bool
fn is_dir(path: Str) -> bool
fn create_dir(path: Str) -> void ! IoError
fn create_dir_all(path: Str) -> void ! IoError
fn remove_file(path: Str) -> void ! IoError
fn remove_dir(path: Str) -> void ! IoError
fn rename(from: Str, to: Str) -> void ! IoError
fn entries(path: Str) -> DirEntries ! IoError
fn entries_bytes(path: Str) -> RawDirEntries ! IoError
fn read_dir(path: Str, max_entries: int = 65536) -> List[Text] ! IoError
fn sync_dir(path: Str) -> void ! IoError
pub struct Metadata { pub size: int, pub is_file: bool, pub is_dir: bool }
fn metadata(path: Str) -> Metadata ! IoError
fn file_size(path: Str) -> int ! IoError
```

`write` and `write_bytes` create or truncate a file. `write` writes the UTF-8
bytes of `text` unchanged; `write_bytes` writes the supplied bytes. Neither
call is atomic or necessarily durable. An error after opening can leave a
truncated or partially written file.

Use `write_atomic` or `write_bytes_atomic` to publish a complete replacement.
The operation opens the parent directory once, writes to a new file in that
directory, closes it, then publishes it with one same-directory rename. When
replacing an existing file on a filesystem that supports atomic rename, a
concurrent open sees either the old file or the complete new file, not an
intermediate version. Existing handles
and other hard links still refer to the old file. If the destination is a
symlink, replacement changes the link's directory entry, not its target.
Replacement requires write and search access to the parent directory, but not
permission to list it or write to the old file. It cannot replace a directory. The new file is created with mode
bits no broader than `0600`; it does not preserve destination permissions,
ownership, or other metadata.

Empty paths, embedded NUL, trailing slashes, and final `.` or `..` report
`IoError.InvalidPath`. Failure to open the parent or create the staging file
reports `IoError.Open`. Data writes and the rename report `IoError.Write`;
closing the staging file reports `IoError.Close`. A failed write or close
never attempts the rename. On failure the operation attempts to remove the
staging file without masking the original error. A crash or cleanup failure
can leave a `.vero-atomic-` staging file. The filesystem determines whether
a failed rename can have taken effect, for example on some network mounts.
This synchronous operation borrows the payload and does not buffer another
copy of it. It does not sync file data or directory metadata for crash
durability. Use a parent directory whose writers you trust; this is not a
sandbox or a way to coordinate concurrent writers.

`create_dir` creates one directory; `create_dir_all` creates missing ancestors,
succeeds for an existing directory, and may leave created directories on
failure. `remove_dir` removes only an empty directory. `rename` uses the host
filesystem's rename rules, including restrictions on replacement or moves
across filesystems.

`metadata` follows symlinks and returns the OS byte size and file-kind
flags from one query. It reports errors rather than treating a missing or
inaccessible file as a negative answer. The boolean probes `exists`,
`is_file` and `is_dir` follow symlinks and return `false` when metadata is
unavailable, including for invalid paths or dangling symlinks. `file_size`
returns the size of a regular file in bytes, follows symlinks, and reports
`IoError.TooLarge` if the size does not fit in `int`.

`entries`, `entries_bytes` and `read_dir` yield names, not paths, in OS
iteration order, without `.` or `..`. Use `std.path.join` to join a UTF-8
name to the query directory.

`entries` opens an affine `DirEntries` cursor implementing
`EachStream[Str, IoError]`. Traversal is synchronous and advances one
entry at a time without collecting the directory. Each name is valid
only during its visit; use `Text.from(name)` to keep an owned copy.
The cursor keeps one name at a time; the host directory iterator can
buffer entries and allocate the current name.
When a loop breaks or `.find` matches, the cursor stays immediately
after that entry. Later traversals at EOF succeed without visits.
An invalid UTF-8 name returns `IoError.InvalidUtf8` and consumes that
entry, so a later traversal can try the remaining entries. An OS iteration
error returns `IoError.Read`; resumption after that error is not guaranteed.
Dropping the cursor closes the directory.

`entries_bytes` opens an affine `RawDirEntries` cursor implementing
`EachStream[Span[u8], IoError]`. Each visit lends the name's raw OS bytes
without UTF-8 validation, even for names that `entries` rejects. Copy the
bytes with `List.from(name)` to keep them. Stop, resume and drop behavior
otherwise match `entries`.

`read_dir` collects owned UTF-8 names in a `List[Text]`. Only `read_dir`
takes `max_entries`, which counts names, not bytes. A negative limit
returns `IoError.Argument` before opening the directory. Exactly the
limit is allowed, so zero succeeds only for an empty directory. One more
entry returns `IoError.TooLarge`. A non-UTF-8 name within the limit returns
`IoError.InvalidUtf8`. On failure, the directory is closed and collected
names are discarded.

`sync_dir` opens the directory and makes a blocking POSIX `fsync` request
for the directory itself, asking the host to persist directory entries
created, renamed, or removed in it. Syncing a file with `File.sync_all`
does not do this step, and `sync_dir` does not sync file data. Empty paths
and paths containing NUL return `IoError.InvalidPath`; a missing directory
returns `IoError.NotFound`; a path that is not a
directory returns `IoError.Read`; a host refusal to sync returns
`IoError.Sync`. On macOS this requests `fsync`, not `F_FULLFSYNC`. The
filesystem and device determine what survives power loss; this is not a
crash-durability guarantee by itself.

Fallible operations reject empty paths and embedded NUL as
`IoError.InvalidPath`. Unless a [specific error](#stdio) applies, filesystem
failures are categorized by operation:
opening as `Open`, metadata and directory iteration as `Read`, writing
and directory changes as `Write`, and an explicit close failure as `Close`.

## `std.path`

These functions are implemented in [Vero source](../stdlib/path.vro),
bundled with the compiler and checked like other imported modules.

```vero
fn join(base: Str, part: Str) -> Text
fn parent(p: Str) -> Option[Str] from p
fn file_name(p: Str) -> Option[Str] from p
fn extension(p: Str) -> Option[Str] from p
fn stem(p: Str) -> Option[Str] from p
fn is_absolute(p: Str) -> bool
fn clean(path: Str) -> Text ! AllocationError
fn with_extension(path: Str, ext: Str) -> Text
```

These helpers treat only `/` as a separator. They do not consult the OS,
resolve symlinks or validate filesystem names. Only `clean` normalizes
`.` and `..`.
`is_absolute` tests for a leading `/`. `join` copies into owned text,
ignoring `base` when `part` is absolute. Otherwise it inserts `/` only
when both arguments are nonempty and `base` does not end in `/`. An
empty argument contributes no bytes. Other separators are left intact.
`join` does not guarantee that the result stays under `base`.

`clean` collapses repeated separators, drops `.` and cancels `..` against
preceding ordinary components. It keeps unmatched parents on relative paths
and never climbs above `/`. Empty relative results become `.`. For example,
`clean("a//b/../../..")?` returns `..`. It takes linear time, allocates an
owned result and uses a stack of component offsets proportional to the
maximum unresolved depth.

`with_extension` replaces the final extension, adding a dot before a
nonempty `ext`. Pass `""` to remove the extension. It preserves trailing
slashes and leaves paths without a name, or ending in `.` or `..` components,
unchanged. It returns owned text and copies the supplied extension literally.
Both operations trap on allocation refusal.

The four component functions scan the path and return zero-copy views.
They ignore trailing `/` characters. The empty path and an all-slash path
(such as `/`) have no components. `file_name` returns the final component;
`parent` returns the prefix before it, without trailing separators except
for root (so `parent("/a/")` is `Some("/")`). A single relative component
has no parent. `extension` returns the bytes after the last dot in the
name, if that dot is not its first byte and the name is not `..`. `stem`
returns the name without that dot and suffix, or the whole name when there
is no extension. Thus `.gitignore` has no extension, `a.tar.gz` has stem
`a.tar` and extension `gz`, and `a.` has an empty extension.

## `std.net`

These hosted APIs use numeric IPv4 and IPv6 endpoints. They do not
resolve hostnames. `SocketAddr` has `Copy`, `Clone`, `Equal`, `Hash`,
`Debug`, `Display`, `Send`, and `Share`. Equality distinguishes address
family, IP, port, and IPv6 scope ID. Display includes the port and
brackets an IPv6 address.

```vero
# SocketAddr
fn v4(a: u8, b: u8, c: u8, d: u8, port: u16) -> SocketAddr
fn parse(s: Str) -> SocketAddr ! IoError
fn port(self) -> u16

# TcpListener
fn bind(addr: SocketAddr) -> TcpListener ! IoError
fn local_addr(self) -> SocketAddr ! IoError
fn accept(self) -> (TcpStream, SocketAddr) ! IoError
fn close(mut self) -> void ! IoError

# TcpStream
fn connect(addr: SocketAddr) -> TcpStream ! IoError
fn local_addr(self) -> SocketAddr ! IoError
fn peer_addr(self) -> SocketAddr ! IoError
fn read(mut self, mut buf: MutSpan[u8]) -> int ! IoError
fn close(mut self) -> void ! IoError

# UdpSocket
fn bind(addr: SocketAddr) -> UdpSocket ! IoError
fn local_addr(self) -> SocketAddr ! IoError
fn send_to(self, data: Span[u8], addr: SocketAddr) -> int ! IoError
fn recv_from(mut self, mut buf: MutSpan[u8]) -> (int, SocketAddr) ! IoError
fn close(mut self) -> void ! IoError
```

`parse` accepts numeric `ip:port` (IPv4) or `[ip]:port` (IPv6, with an
optional numeric scope ID) and returns `IoError.Argument` for invalid
input. Bind with port zero to request an OS-assigned port, then use
`local_addr` to retrieve it. `TcpListener.bind` also starts listening;
`accept` returns an independent connected stream and its peer address.
`TcpStream.read` fills only the returned prefix. Zero on a nonempty
buffer means EOF; an empty buffer performs no read. UDP sends and receives
one datagram per call. `recv_from` returns the number of bytes copied and
the sender's address; bytes beyond the buffer are discarded by the OS.
A zero count is not an EOF marker for UDP.

`TcpStream` implements `TextSink`, `Write`, `Output`, and `ProgressWrite`
with `IoError` as its writer error:

```vero
fn write_str(mut self, text: Str) -> void ! IoError
fn write_all(mut self, input: Span[u8]) -> void ! IoError
fn flush(mut self) -> void ! IoError
fn write_some(mut self, input: Span[u8]) -> (int, Result[void, IoError])
fn write_progress(mut self, bytes: Span[u8]) -> int ! IoError
```

`write_all` retries the unwritten suffix;
`write_some` reports the accepted prefix and outcome, and `write_progress`
is the `ProgressWrite` default. There is no Vero-side TCP write buffer:
`flush` checks that the stream is open but does not wait for peer receipt.
An accepted write means acceptance by the local OS, not by the peer.

Sockets are affine and `Send`, not `Share`. `close` invalidates the
handle on either outcome and succeeds on an already closed handle.
Dropping a live socket closes it best-effort without waiting. Ordinary
OS failures (including connection refusal) in `bind`, `connect`, or
`accept` give `IoError.Open` and return no new socket. Address queries and
receives default to `IoError.Read`, writes and flush default to `IoError.Write`,
and an OS close error reports `IoError.Close`. Existing sockets are not
implicitly closed on other failures.

`connect`, `accept`, receives, and sends or writes can suspend. Nonblocking
syscalls retry interrupts and park the current fiber on readiness when
necessary; a readiness race can park it again. The runtime deregisters
any cancelled wait before the call returns `IoError.Cancelled`. The
syscalls are the only operations that access the buffers, and checked
loans protect them for the whole call. A completed operation keeps its
ordinary outcome. Cancellation does not undo accepted bytes;
`write_some` and `write_all_progress` preserve the accepted prefix as
specified under [exact write progress](#exact-write-progress).

## `std.env`

Hosted targets provide read-only access to process arguments, the
process environment, and directory discovery. Freestanding targets
omit `std.env`.

```vero
fn args() -> Args
```

`Args` is `Copy`, `Send`, and `Share`. It reads the host's immutable
program-long `argv` storage, so returned `Str` and `Span[u8]` views carry
static storage and need no loan on `Args`. In a C-hosted native library
without a Vero executable entry point, `args()` is empty and no program
name is available. The library does not change the host's `SIGPIPE`
disposition.

```vero
fn len(self) -> int
fn is_empty(self) -> bool
fn get(self, index: int) -> Option[Str] ! Utf8Error
fn get_bytes(self, index: int) -> Option[Span[u8]]
fn program(self) -> Option[Str] ! Utf8Error
fn program_bytes(self) -> Option[Span[u8]]
fn bytes(self) -> opaque Each[Span[u8]]
```

`len` counts user arguments excluding `argv[0]`. `get` and `get_bytes`
index user arguments (`0 <= index < len()`); out-of-range indices return
`Ok(None)` and `None`, respectively, without trapping. `get` validates the
selected argument as UTF-8 in O(arg length) without copying and returns
`Err(Utf8Error)` on invalid UTF-8. `program` and `program_bytes` inspect
`argv[0]` when supplied by the host. `Args` implements
`Each[Str, Utf8Error]` over user arguments (validating each argument in
order and failing on the first invalid UTF-8), while `bytes` traverses raw
user arguments without UTF-8 validation. All `Args` operations are
non-suspending and allocate nothing.

```vero
fn get_var(name: Str) -> Option[Text]
fn current_dir() -> Text ! IoError
fn temp_dir() -> Text
```

`get_var` returns an owned UTF-8 copy of the environment value, including
an empty value. It returns `None` for an unset name, a non-UTF-8 value, or
an empty name or one containing `=` or NUL. `current_dir` returns
an owned path or reports `IoError.Read` for an OS failure and
`IoError.InvalidUtf8` for a non-UTF-8 path. `temp_dir` returns the host's
configured temporary directory, falling back to `/tmp` if the path is
empty or not UTF-8. It neither creates the directory nor checks its
permissions. These operations allocate for owned results.

## `std.process`

`report(problem, context: path)` requires a `Diagnostic` problem.
It marks the command unsuccessful and
attempts one [bounded diagnostic](spec/07-numerics-and-text.md#command-diagnostics)
on stderr. The optional `Str` context is appended after `: ` when nonempty.
Unlike text in the problem, context is printed verbatim. Both arguments
are borrowed only for this call. Execution continues even if stderr fails.

```vero
import std.process.report

fn main() {
    for input in ["10", "bad", "20"] {
        let n = int.parse(input) catch problem => {
            report(problem, context: "reading a count")
            continue
        }
        print(n)?
    }
}
```

This prints both valid numbers and exits with status 1. An explicit
nonzero exit status is preserved.

```vero
# Command methods
fn new(program: Str) -> Command
fn arg(mut self, arg: Str) -> void
fn env(mut self, key: Str, val: Str) -> void
fn cwd(mut self, dir: Str) -> void
fn stdin_bytes(mut self, input: Span[u8]) -> void
fn status(self, timeout_ms: int = 30000) -> int ! IoError
fn output(mut self, max_bytes: int = 67108864, timeout_ms: int = 30000) -> ProcessOutput ! IoError
fn stream(mut self, visit: (OutputChannel, Span[u8]) -> Control ! IoError, timeout_ms: int = 30000) -> Option[i32] ! IoError

pub enum OutputChannel { Stdout, Stderr }
pub struct ProcessOutput { pub status: i32, pub stdout: Bytes, pub stderr: Bytes }
fn success(self) -> bool

fn exit(code: i32) -> never
```

`Command` owns the program and copies each argument as written. It does
not split arguments or parse a shell command line. `env` overrides one
inherited variable and `cwd` sets the child's working directory. Neither
changes the parent. For a program without a slash, lookup uses `PATH`.
`stdin_bytes` copies arbitrary bytes for replay on each run. These setters
can allocate and the last setting wins, per key for `env`.

`status` inherits stdout and stderr and returns the exit status without
capturing output. By default
`status` also inherits stdin; `output` and `stream` use the null device.
With configured input all three write to a pipe and close it after the last
byte, immediately for empty input. Input writes share the deadline and are
polled alongside captured output so a full pipe cannot prevent draining
another. Early pipe closure can return `BrokenPipe`. Subprocess I/O blocks
the calling worker without fiber parking or cancellation.

`output` collects arbitrary bytes into two owned buffers. `max_bytes` limits
their combined length: exactly the limit is allowed; one more byte returns
`IoError.TooLarge`. A zero byte limit allows only empty output. Dropping
`ProcessOutput` releases the buffers it still owns. `success` tests for
status zero.

`stream` calls `visit` serially with a channel and a nonempty chunk of at
most 8192 bytes. It preserves byte order within each channel, but neither
chunk boundaries nor the order between channels are specified. A chunk can
contain arbitrary bytes, including NUL or invalid UTF-8. The span borrows a
single reusable buffer without copying, only for that visit. The operation
uses bounded memory regardless of total output; any memory used by the
visitor is separate. Use `std.collections.Control`: `.More` continues the
drain, and `.Stop` ends it. A nonfallible visitor can be used with an adapter
such as `|channel, chunk| Ok(visit(channel, chunk))`. Use `stream` to inspect
or filter bytes as they arrive; direct file redirection alone does not let
the caller inspect each chunk.

All three operations use one monotonic deadline starting before spawn and
covering pipe I/O and the direct child's exit. `stream` checks that same
deadline before offering another visit. A visitor that stops or fails is
handled before checking the deadline again. Negative limits or timeouts return
`IoError.Argument` before spawning; a zero timeout returns `IoError.Timeout`
without spawning a valid command. A descendant keeping a pipe open can
cause a timeout even after the direct child exits. A visitor, OS spawn, or
cleanup may delay the return past the deadline.

After both EOFs and reaping the direct child, `stream` returns `Some(status)`.
On `.Stop`, a visitor error, an I/O error, or timeout, the runtime closes
the configured pipes, kills the direct child if still running, and reaps it. If reaping
cannot be established, the result is `IoError.Close`; otherwise `.Stop`
returns `None` and errors propagate unchanged. The runtime neither waits
for nor kills a process group. Failure returns no partial capture and does
not undo chunks already delivered or any other completed effects.

A nonzero child status is not an I/O error. The status is the exit code, or
`128 + signal` after termination by a signal. An invalid program path
or working directory (empty or containing NUL) returns `IoError.InvalidPath`.
A NUL in an argument, key or environment value, or an empty key or one
containing `=`, invalidates the builder; subsequent runs return
`IoError.Argument`. Spawn errors report `IoError.Open`; unclassified input
write failures return `IoError.Write`, and other pipe or wait failures
default to `IoError.Read`. A valid builder remains
reusable after completion, stop, or failure. Dropping it releases its
configuration.
`exit` terminates the entire process with the given status, without
running Vero lexical cleanup or defers. On POSIX, the process's parent
observes only the low eight bits of the status.

## `std.math`

`PI`, `E`, and `TAU` are `f64` constants for π, Euler's number, and 2π.
The scalar operations below are available as functions (`math.sqrt(x)`)
and as methods (`x.sqrt()`). For a call with several operands, all have
the same type. There is no implicit conversion between float widths.

| Operations | Operands and result |
|---|---|
| `abs(x)`, `clamp(x, lo, hi)` | `f32`, `f64`, or any built-in integer type; returns the operand type. |
| `sqrt(x)`, `floor(x)`, `ceil(x)`, `round(x)`, `trunc(x)` | `f32` or `f64`; returns the operand type. |
| `min(x, y)`, `max(x, y)` | `f32` or `f64`; returns the operand type. |
| `sin(x)`, `cos(x)`, `tan(x)`, `atan2(y, x)` | `f32` or `f64`; angles are in radians. |
| `exp(x)`, `ln(x)`, `log2(x)`, `log10(x)`, `pow(base, exponent)` | `f32` or `f64`; returns the operand type. |
| `is_nan(x)`, `is_infinite(x)`, `is_finite(x)` | `f32` or `f64`; returns `bool`. |

`round` rounds to the nearest integer, ties to even; `trunc` rounds
toward zero. `min` and `max` propagate NaN and order `-0.0` before
`+0.0`. `clamp` traps unless `lo <= hi`, including when a float bound
is NaN. It returns `x` unchanged if neither bound compares outside it,
including when `x` is NaN. Signed integer `abs` traps on the minimum
representable value; unsigned `abs` returns its input. These operations
do not allocate or suspend. Transcendental results can vary with the
native math library.

## `std.sync`

### Shared ownership

`Shared[T]` uses a worker-local reference count. `Shared[T]` and
`Weak[T]` are affine and neither `Send` nor `Share`.

```vero
fn Shared.new(take v: T) -> Shared[T]
fn Shared.try_new(take v: T) -> Shared[T] ! (AllocationError, T)
fn share(self) -> Shared[T]
fn downgrade(self) -> Weak[T]
accessor inspect(self) -> read T
```

`Weak[T]` provides

```vero
fn share(self) -> Weak[T]
fn upgrade(self) -> Shared[T]?
```

`Arc[T]` uses an atomic reference count. `Arc[T]` and `ArcWeak[T]` are
affine and implement both `Send` and `Share` when `T: Send + Share`.

```vero
fn Arc.new(take v: T) -> Arc[T]
fn Arc.try_new(take v: T) -> Arc[T] ! (AllocationError, T)
fn share(self) -> Arc[T]
fn downgrade(self) -> ArcWeak[T]
accessor inspect(self) -> read T
```

`ArcWeak[T]` provides

```vero
fn share(self) -> ArcWeak[T]
fn upgrade(self) -> Arc[T]?
```

For both families, `new` traps on allocation refusal and `try_new`
returns the unaccepted owner with the error. `share` retains a handle
of the same kind and `downgrade` creates a weak handle while retaining
the receiver's strong ownership. The last strong drop destroys the
payload. `upgrade` returns a new strong handle if the payload is still
alive, or `None` otherwise. An `ArcWeak` upgrade and the last strong drop
are ordered atomically. Any derived read depends on a live strong handle.
`inspect` yields only a shared read place, even when the caller has
exclusive access to the handle.

### Mutexes

`Mutex[T]` is non-poisoning and implements `Send` and `Share` when
`T: Send`.

```vero
fn Mutex.new(take v: T) -> Mutex[T]
fn lock(self) -> MutexGuard[T] from self
fn try_lock(self) -> MutexGuard[T]? from self
```

`MutexGuard[T]` is affine, worker-confined, and dependent on its mutex.
It provides

```vero
accessor access(mut self) -> mut T
accessor inspect(self) -> read T
fn unlock(take self) -> void
```

`unlock` consumes the guard and releases the lock. Implicit `Drop` also
releases it. A guard cannot be released while a derived access is live.
`lock` is non-cancellable. On contention it parks the waiting fiber, or
blocks the waiting OS thread in a freestanding thread profile.
`try_lock` is non-blocking and returns `None` if the lock is unavailable.
Both forms of release publish prior writes to the next successful
`lock` or `try_lock`, including a waiting caller. See
[host visibility](spec/08-concurrency-and-compute.md#host-visibility).

The guard pins only its holder to the worker. A contending fiber parks
without blocking that worker, so the scheduler can run the holder even
when both use the same worker. Release wakes parked waiters under the
scheduler's fairness policy. Keep guards out of cancellation-aware waits.

### Atomics

`Atomic[T]` implements `Send` and `Share` for `bool`, `i8`, `i16`,
`i32`, `i64`, `u8`, `u16`, `u32`, `u64`, `int`, `uint`, `Ptr[U]`,
and `MutPtr[U]`. The ordering type here is `std.sync.Ordering`.

```vero
pub enum Ordering { Relaxed, Acquire, Release, AcqRel, SeqCst }

fn Atomic.new(v: T) -> Atomic[T]
fn load(self, order: Ordering = .SeqCst) -> T
fn store(self, v: T, order: Ordering = .SeqCst) -> void
fn swap(self, v: T, order: Ordering = .SeqCst) -> T
fn compare_exchange(self, expected: T, desired: T,
    success: Ordering = .SeqCst, failure: Ordering = .SeqCst) -> T ! T
fn fetch_add(self, v: T, order: Ordering = .SeqCst) -> T
fn fetch_sub(self, v: T, order: Ordering = .SeqCst) -> T
```

`swap` returns the previous value. `compare_exchange` stores `desired`
and returns the previous value when it equals `expected`. On mismatch
it returns the observed value as an error and leaves the atomic unchanged.
It has no spurious failure. The fetch operations are integer-only. They
return the previous value and wrap the result modulo `2^width` in
two's-complement representation, using the target width for `int` and
`uint`.

`.Relaxed` guarantees atomicity and per-location modification order.
`.Acquire` and `.Release` apply acquire and release synchronization,
`.AcqRel` applies both. `.SeqCst` applies acquire to reads and release to
writes and participates in the single sequentially consistent order.
Loads accept `.Relaxed`, `.Acquire`,
and `.SeqCst`. Stores accept `.Relaxed`, `.Release`, and `.SeqCst`.
Read-modify-write operations accept all five orderings on success.
For `compare_exchange`, failure accepts `.Relaxed` for any success
ordering, `.Acquire` with `.Acquire`, `.AcqRel`, or `.SeqCst` success,
and `.SeqCst` only with `.SeqCst` success. The compiler rejects constant
invalid orderings. An invalid runtime ordering traps before the operation.

## Task admission

`s.spawn(self, task) -> TaskHandle[R] ! SpawnError from s` is intrinsic to
`Scope`. It takes a shared registrar receiver and a single-use zero-argument
callable returning `R`, bound to registrar `s`. Preparation acquires its
captures. Admission holds the prepared capture loans through the scope drain,
and tasks borrowing `s` may spawn descendant tasks onto `s` while admission
remains open (all admitted descendants are awaited by the same drain).
`SpawnError` reports scheduling refusal, including cancellation before
admission. On refusal the callable never runs, its prepared owned captures
are destroyed, and prepared loans are released.

Use `s.spawn_with(take input, |item| body)` to recover one input of
type `T: Send + Storable`. The result is `TaskHandle[R] ! (SpawnError, T)`.
On success the task owns the input. On refusal the error owns that same
input; other captures follow the ordinary `spawn` rules. Pass a tuple if
several owners must come back together. Neither operation retries.
See [task preparation and cleanup](spec/08-concurrency-and-compute.md#structured-concurrency).

Both operations can return a worker-local result. Dropping the handle
leaves destruction to the producing worker before drain completes.
`join` requires `R: Send` because delivery can cross workers.

Both admission results are `@must_use`. A successful `TaskHandle[void]` can be
discarded without a binding once admission has been handled. Non-`void`
handles are `@must_use`. Inside `s`, the affine `TaskHandle[R] from s`
exposes `join(take self) -> R`. It may suspend while waiting for task cleanup and delivers
the result once. The delivered result's dependencies stay protected
through its last use. Drain destroys an unobserved result before
`s` exits.

The task sees writes made before its captures were handed to the
scheduler. Join publishes that task's writes through cleanup, even on
typed failure. Only drain covers all descendants and abandoned results.
See [host visibility](spec/08-concurrency-and-compute.md#host-visibility).

Hosted `Scope` is `Share` for `spawn`, `spawn_with`, `cancel(self) -> void`, and
`is_cancelled(self) -> bool`, including when borrowed by tasks spawned in it.
`scope s(deadline: instant)`
accepts a monotonic `std.time.Instant`, obtained from `Instant.now()`
and [duration arithmetic](#stdtime). Nested scopes inherit
cancellation and any earlier deadline. The body and admitted tasks
observe the scope's cancellation in cancellation-aware waits, including
through ordinary helper calls. Cancellation wakes those waits and
leaves scope exit responsible for draining admitted tasks and I/O.
An early transfer out of the scope requests cancellation before cleanup
and drain. Normal body completion drains without requesting cancellation.
Use `scope.cleanup(deadline: instant) { ... }` to run cleanup under
a fresh cancellation context bounded by its own `Instant`, including
from a `defer` in an already-cancelled scope.
See [structured concurrency](spec/08-concurrency-and-compute.md#structured-concurrency).

## `std.time`

```vero
fn Duration.ns(n: u64) -> Duration
fn Duration.us(n: u64) -> Duration
fn Duration.ms(n: u64) -> Duration
fn Duration.secs(n: u64) -> Duration
fn Duration.as_ns(self) -> u64
fn Duration.as_ms(self) -> u64
fn Duration.as_us(self) -> int
fn Duration.as_secs(self) -> int

fn SystemTime.now() -> SystemTime
fn SystemTime.unix_secs(self) -> i64
fn SystemTime.unix_nanos(self) -> i64

fn Instant.now() -> Instant
fn Instant.after(self, duration: Duration) -> Instant
fn Instant.elapsed(self) -> Duration
fn Instant.duration_since(self, earlier: Instant) -> Duration

fn sleep(d: Duration) -> void ! Cancelled
fn sleep_until(deadline: Instant) -> void ! Cancelled
```

`Duration` represents a nonnegative whole number of nanoseconds up to
`u64.max`. Constructors convert their named units and saturate on
overflow. `as_us`, `as_ms` and `as_secs` truncate to whole microseconds,
milliseconds and seconds, respectively. `Duration` and
`Instant` implement `Equal` and `Order` by magnitude and by monotonic
clock reading, respectively. `Instant.now` reads the hosted monotonic
clock. `after` saturates at the greatest instant. `duration_since`
saturates at zero for a later `earlier` argument and at the greatest
duration on overflow. `elapsed` is `Instant.now().duration_since(self)`.

`SystemTime.now()` samples the hosted wall clock. `unix_nanos` returns
signed nanoseconds relative to 1970-01-01 00:00:00 UTC, saturated to the
`i64` range. `unix_secs` rounds this reading down to whole seconds. The
wall clock may jump backwards; use `Instant` for deadlines and elapsed time.

`sleep` waits until `Instant.now().after(d)` using one initial clock
reading. `sleep_until` waits for an absolute monotonic deadline. Both
are hosted `may_suspend` operations that park the current fiber and
preserve its worker pin. An already-cancelled context fails immediately.
Otherwise a reached deadline succeeds, including one already reached
on entry. Cancellation that wins before timer completion returns
`Err(Cancelled)`. `Cancelled` is the same standard unit error exported
by `std.sync` and `std.time` and implements `Debug`.

## Bounded channels

`std.sync.Channel[T].bounded(capacity: int) -> (Sender[T], Receiver[T]) ! ChannelError`
reserves an empty FIFO with fixed positive capacity. Creation can fail
on invalid capacity or allocation refusal. Channels accept storage-eligible
owned `T` without scoped view dependencies. The affine endpoints
support shared or cloned producers and one consumer. With `T: Send`,
the sender is `Send + Share` and the receiver is `Send`.

```vero
enum SendError[T] { Closed(T), Cancelled(T) }
enum RecvError { Cancelled }

fn Sender.send(self, take item: T) -> void ! SendError[T]
fn Sender.clone(self) -> Sender[T]
fn Sender.close(take self) -> void
fn Receiver.recv(mut self) -> T? ! RecvError
fn Receiver.close(self) -> void
```

A full queue parks senders. An empty, open queue parks its receiver.
Cancellation interrupts waits, not immediately ready operations. Even in a
cancelled scope, a send can fill a free slot and a receive can take a
queued item. A closed sender path returns the item, and a closed,
drained receiver returns `None`. Both waits are `may_suspend` and preserve
worker pinning.
Each send has one commit point when the queue or receiver accepts
ownership. If close or cancellation wins before commit, return
`.Closed(item)` or `.Cancelled(item)` with the actual unaccepted
owner. Once committed, the send succeeds and later cancellation cannot
reclaim the item. A receive completes by taking an item as `Some(item)`
or observing a closed and drained queue as `None`. Cancellation that
wins before completion fails with `.Cancelled` and leaves queued items
available.

`Sender.clone` explicitly retains an independent sender handle in
constant time without allocating a queue. Consuming `Sender.close` or
dropping a sender releases that handle immediately. The queue closes
for receive when the last sender closes or drops, so a receiver drains
buffered items in FIFO order before seeing `None`. `Receiver.close`
idempotently shuts down the queue from the consumer side and still
allows draining. Dropping the receiver shuts down the queue and destroys
remaining buffered owners once. Queue closure prevents new sends from
committing and wakes waiters. Handle counting and closure synchronize
with concurrent operations. Cloning, closing, and endpoint cleanup
are non-suspending.

Receiving an item makes writes preceding its send visible. A successful
send does not confirm processing, even if the sender waited for space.
If the receiver never called `close`, `None` makes writes preceding each
sender's close or drop visible. After receiver close, rely only on the
individual items for publication, not on `None`. Join or drain to observe
later producer cleanup. See
[host visibility](spec/08-concurrency-and-compute.md#host-visibility).

## `std.simd`

`Simd[T, N]` is an inline value with `T: SimdLane` and compile-time
`1 <= N <= 64`. The sealed lane trait, representation, and arithmetic follow
[portable SIMD](spec/07-numerics-and-text.md#portable-simd). It is
`Copy`, `Transfer`, and `Zeroable`. `Mask[N]` is a `Copy` value
with one boolean per lane.

`Mask[N]` supports lane-wise `&`, `|`, `^`, and `~` and these queries:

```vero
fn any(self) -> bool
fn all(self) -> bool
fn to_bits(self) -> u64
fn extract(self, index: Index[N]) -> bool
```

`any` tests whether at least one lane is true; `all` requires every lane.
`extract` reads one lane. `to_bits` sets bit `i` for each true lane `i`,
with lane zero in the least significant bit.

Integer vectors provide [wrapping arithmetic and `count_ones`](#integer-methods)
lane by lane. Each operand and result has type `Simd[T, N]`, including
shift counts and population counts. Use `splat` for a shared shift count.
These operations take O(N) work and allocate no storage on the heap.

```vero
fn Mask.from(lanes: Array[bool, N]) -> Mask[N]
fn splat(value: T) -> Simd[T, N]
fn eq(self, other: Simd[T, N]) -> Mask[N]
fn ne(self, other: Simd[T, N]) -> Mask[N]
fn lt(self, other: Simd[T, N]) -> Mask[N]
fn le(self, other: Simd[T, N]) -> Mask[N]
fn gt(self, other: Simd[T, N]) -> Mask[N]
fn ge(self, other: Simd[T, N]) -> Mask[N]
fn select(mask: Mask[N], if_true: Simd[T, N], if_false: Simd[T, N]) -> Simd[T, N]
fn extract(self, lane: Index[N]) -> T
fn replace(self, lane: Index[N], value: T) -> Simd[T, N]
fn reduce_sum(self) -> T
fn reduce_min(self) -> T
fn reduce_max(self) -> T

fn masked_load(src: Span[T], base: int, mask: Mask[N],
    fallback: Simd[T, N]) -> Simd[T, N]
fn masked_store(self, mut dst: MutSpan[T], base: int, mask: Mask[N]) -> void
```

Use `Simd.splat(value)` when the expected vector type supplies `T` and
`N`, or `Simd[T, N].splat(value)` otherwise. For example, with
`v: Simd[u64, N]`, `v >> Simd.splat(64)` traps, whereas
`v.wrapping_shr(Simd.splat(64))` returns `v`.

Value-only operations are `portable` on CPU and GPU. `replace` returns
a vector with the selected lane replaced. Sum uses the scalar addition
and accumulation order specified in [portable SIMD](spec/07-numerics-and-text.md#portable-simd).
Min and max return the smallest and largest lane, respectively. Floating
min and max propagate NaN and order negative zero below positive zero.
Masked loads and stores on host spans operate in host space.
Active lane `i` accesses element `base + i` with ordinary checked
indexing. Inactive lanes evaluate no address, load the corresponding
fallback lane, and leave destination memory untouched on store.
The operations allocate no storage and carry no span loan beyond the call.

## `std.compute` and `std.gpu`

### Storage and views

`compute.Tensor[T]` currently owns a one-dimensional host sequence.
`compute.Tensor.from_span` copies the input elements in order. The tensor
retains no loan on the input, and construction performs no GPU upload.
General tensor slicing and tiling are design targets. A GPU block's
`tabulate` returns a `Tile` that lends read-only access to workgroup
scratch, not a slice of a `Tensor`.

`Index[N]` is a checked integer in `0..N`.
`Index[N].from(i: int) -> Index[N]` traps unless `0 <= i < N`.
For example, `v.extract(Index.from(i))` checks `i` against the lane count.
`Index[N].try_from(i: int) -> Index[N] ! NumericError` succeeds exactly
when `0 <= i < N`. It fails when `N <= 0`, `i < 0`, or `i >= N`.
Both conversions take constant time and allocate no storage.
An index widens losslessly to `int` in integer arithmetic. An `R`-by-`C`
tile uses `Index[R]` for its row and `Index[C]` for its column.

`std.compute` exports `DeviceSpan[T]` and `DeviceMutSpan[T]` for
shared and exclusive contiguous device regions, respectively. Both
expose `len(self) -> int` on the host for describing launch or
transfer regions. Only executing device code can directly index
their elements. `DeviceMutSpan[T].as_span(self) -> DeviceSpan[T] from self`
lends the same range for shared access in constant time, excluding
overlapping writes while the resulting view is live.

`portable fn` supplies the common CPU and GPU ceiling. GPU kernels add
grid and workgroup operations. See
[memory spaces and transfer](spec/08-concurrency-and-compute.md#memory-spaces-and-transfer).

In `std.gpu`, device kernels can use the following operations for
`T: SimdLane`. Their mask and fallback rules match the host
[SIMD operations](#stdsimd). Active lanes must satisfy the kernel's
bounds and disjointness proof.

```vero
fn DeviceSpan.masked_load[const N: int](self, base: int, mask: Mask[N],
    fallback: Simd[T, N]) -> Simd[T, N]
fn DeviceMutSpan.masked_store[const N: int](mut self, base: int, mask: Mask[N],
    value: Simd[T, N]) -> void
```

### Mapping to a host result

```vero
enum Target { Cpu, Gpu(GpuTarget), Tensor(TensorTarget) }
enum ReducePolicy { FixedTree, WrappingSum }

fn accelerators() -> List[Target]
fn Tensor.from_span[T: Transfer + Copy](input: Span[T]) -> Tensor[T] ! Error
fn map_reduce[T: Transfer, U: Transfer](
    target: Target, input: Tensor[T], map: (T) -> U,
    reduce: (U, U) -> U, take seed: U, policy: ReducePolicy,
) -> U ! Error
fn map_to_host[T: Transfer, U: Transfer](
    target: Target, input: Tensor[T], map: (T) -> U,
) -> List[U] ! Error
```

Choose `.Cpu` explicitly. `compute.accelerators()` currently returns an
empty list or one `.Gpu` with an opaque `GpuTarget` selector. Discovery
does not guarantee admission for a later operation. `.Tensor` and its
opaque `TensorTarget` selector are reserved for future placement; there
is no TPU discovery or execution yet.

`map_to_host` and `map_reduce` borrow the host tensor and complete before
returning. GPU placement includes the transfers and does not silently fall
back to the CPU. `compute.Error` distinguishes `Allocation`, `Unavailable`
and `Execution`. Mapping and reduction callables must satisfy the portable
ceiling and the selected placement's capture and transfer rules. A portable
function or an eligible owned closure can supply a mapper. GPU captures
transfer as individual values.

`map_reduce` does not materialize the full mapped tensor. GPU reduction
uses scratch buffers for partial results and waits between passes.
`.FixedTree` preserves logical order within a fixed tree whose grouping
is independent of worker count. `.WrappingSum` requires fixed-width
integer addition modulo the accumulator width and permits regrouping of
that sum. The seed combines once with the reduced value, and empty
input returns the seed. `map_to_host` includes output allocation and
required transfers, returning a completed host owner in logical order.

### Byte histogram

```vero
fn compute.histogram_u8(target: Target, input: Span[u8]) -> Array[u64, 256] ! Error
```

`compute.histogram_u8` borrows host bytes directly, without requiring a
`Tensor`. It returns completed counts on the host: bin `i` counts bytes
with value `i`. Empty input yields zeroed bins. CPU and GPU paths return
the same counts.

### GPU geometry and transfer

```vero
fn open() -> Device ! Error
fn linear(n: int) -> Launch[1, 1]
fn tiled[const R: int, const C: int](groups: (int, int)) -> Launch[R, C]

fn upload[T: Transfer + Copy](self, input: Span[T]) -> DeviceBuffer[T] ! Error
fn allocate_zeroed[T: Zeroable](self, n: int) -> DeviceBuffer[T] ! Error
fn allocate_filled[T: Transfer + Copy](self, n: int, val: T) -> DeviceBuffer[T] ! Error
fn span(self) -> DeviceSpan[T] from self
fn span_mut(mut self) -> DeviceMutSpan[T] from self
fn len(self) -> int
```

`gpu.open` opens the default supported device. `gpu.Error` reports
device discovery, allocation, admission, transfer, or execution failure.
A device buffer owns initialized elements. `upload` completes a copy
from a host span. `allocate_zeroed` uses the compiler-checked
[`Zeroable` marker](spec/08-concurrency-and-compute.md#memory-spaces-and-transfer)
to initialize every element with its valid all-zero representation.
`allocate_filled` repeats a valid value by
its transferable representation. `span` and `span_mut` belong to
`DeviceBuffer[T]` and produce shared and exclusive loans respectively.
Both span types count lengths in elements. An exclusive span
cannot be duplicated. Device operations borrow the device handle for
reading and manage admission and allocation through it.

`Launch[R, C]` is a host descriptor for a kernel taking
`gpu.Grid[R, C]`. `linear(n)` requests `n` one-lane workgroups.
`tiled[R, C]((gx, gy))` requests a grid of `gx` by `gy` workgroups,
each with `R` rows and `C` columns. Empty grids do no work and are
admissible only when the kernel's required coverage is satisfied.
Admission checks counts, extent arithmetic, shape, device limits,
the kernel's published requirements, and the conditions for its checked
access proof before enqueueing.

A direct GPU kernel accepts at most 30 arguments after its `Grid`
parameter. Each is a `Transfer` value, a shared `DeviceSpan` or a
`mut DeviceMutSpan`. The kernel's parameter intents determine how to
forward those arguments to `submit`.

```text
Device.submit(self, kernel: kernel[gpu] (Grid[R, C], Args...) -> void,
              geometry: Launch[R, C], args: Args...) -> Completion[void] ! gpu.Error
Device.download_async[T: Transfer + Copy](self, src: DeviceSpan[T],
    mut dst: MutSpan[T]) -> Completion[void] ! gpu.Error
Completion[R].wait(take self) -> R ! gpu.Error
```

`submit` and `download_async` borrow storage. A refusal releases the
prepared loans. After admission, the loans protect the spans until
completion or proven quiescence. `download_async` checks device association
and matching lengths before admission and copies initialized elements.

Consume the handle with `wait()` to observe the result and release those
loans, even on failure. An admitted job can leave completed writes in place;
typed destinations remain initialized and valid. Discarding the handle
does not release the loans early. The enclosing scope still drains the work.
The [transpose specimen](specimens/gpu-transpose/main.vro) explicitly waits
after each kernel before reusing its buffers and again before reading the
host result.

On the experimental CUDA backend, a failed wait does not copy staged data
into the host destination. The runtime retries synchronization, not the
operation. If it still cannot confirm that the stream has finished, it
aborts the process rather than returning access to storage the GPU may
still be using. This applies to scope cleanup as well as explicit waits.

### GPU tiled transpose

```vero
# Grid[R, C]
fn groups(self) -> (int, int)
fn block(self) -> Block[R, C]

# Block[R, C]
fn index(self) -> (int, int)
fn lane(self) -> (Index[C], Index[R])
fn tabulate[T: Transfer](self, cell: (Index[R], Index[C]) -> T) -> Tile[T, R, C] from self
fn sync(self) -> void
```

`grid.groups()` returns the workgroup counts `(gx, gy)`. A kernel's
`requires` predicate can use `grid.groups().0` and `grid.groups().1` to
check coverage before launch. `grid.block()` identifies the executing
workgroup. Its `index()` and `lane()` coordinates are ordered `(x, y)`.
Coordinates widen directly in expressions such as `by * side + r`.
`tabulate` passes `(row, column)` to its callback
and publishes a read-only tile after initializing every cell. The
callback supplies padding or a mask with a defined fallback for tail
cells. Both `tabulate` and `sync` require workgroup-uniform
participation. `grid.partition(mut xs)` assigns each element to exactly
one lane. A lane can receive an empty slice or multiple elements. See
[direct GPU kernels](spec/08-concurrency-and-compute.md#direct-gpu-kernels).

### Owned submission and dependent passes

**Design target, not a current API.** Owned submission would return the
original owners unchanged on refusal and transfer them to the work on
admission. Completion would return the storage and outcome after the last
hardware access, including on failure.

An explicit dependency would let a successor use a predecessor's results
without a host copy or wait between passes. Refusing the successor would
leave the predecessor handle and completion obligation with the caller.
If the predecessor failed, work requiring its result would not run. All
admitted operations that could still access the storage would drain before
release. For current borrowed submissions, use the explicit waits above.
