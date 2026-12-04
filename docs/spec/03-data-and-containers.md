# 3. Data, Containers, and Allocation Policy

## Nominal and structural data

Structs have named fields. Field initializers evaluate once in written order.
On destruction, initialized fields are destroyed in declaration order after
any custom `Drop`. Enums support unit, positional, and named-field variants.
Only the active variant's initialized payload is destroyed, in declaration
order. Constructing an aggregate acquires its components under the
[ownership rules](02-ownership-and-borrowing.md#values-storage-and-copy).
If construction exits early, cleanup destroys the components already acquired.

```vero
pub struct Page['a] {
    pub bytes: ByteView['a],
    pub offset: int,
}

pub enum Decode[T] {
    NeedMore,
    Value(T),
    Invalid { offset: int },
}
```

Tuples are structural products. Write `(A, B)` for a pair type, `(x,)` for a
singleton value, and `()` for the sole value of `void`. Decimal positional
selectors chain left to right, so `nested.0.1` selects the second field of
the first field. Floating-point lexing preserves this selector chain.

Type aliases are transparent and preserve bounds, visibility, `Copy`,
and cleanup. Recursive data requires a nominal struct or enum with finite
inline layout. Indirection through `Box`, `List`, or a reference can break
an inline layout cycle.

`Array[T, N]` owns `N` inline elements, where `N` is a nonnegative constant
of type `int`. `[a, b, c]` evaluates elements left to right. `[v; N]`
evaluates `v` once and requires `T: Copy` even when `N == 0`.
`Array.from_fn(f)` and `Array.try_from_fn(f)` initialize in ascending
index order. On refusal, `try_from_fn` destroys the initialized prefix in
ascending order before cleaning up `f`.

## Ordinary containers and views

`Slice[T]` is an unsized contiguous referent. `ref['a] Slice[T]` and
`mut['a] Slice[T]` carry a pointer and a length of type `int`. The length is
nonnegative and at most `int.max`. A view depends on the backing storage
for its validity.

`List[T]` is an affine growable owner of contiguous elements. An empty
`List[T].new()` requires neither allocation nor `T: Copy`. Destruction
visits elements in ascending index order before freeing backing storage.

`Box[T]` owns an allocated referent, including unsized referents such as
`dyn Trait`. Construction and `into_inner` require `T: Sized`. Use
`.as_ref()` or `.as_mut()` to borrow its contents and `.into_inner()` to
extract the owned value.

```vero
pub type Bytes = List[u8]
pub type ByteView['a] = ref['a] Slice[u8]
pub type ByteViewMut['a] = mut['a] Slice[u8]
```

### Core container operations

| Operation | Contract |
|---|---|
| `List[T].new()` | Empty owner; zero allocation |
| `len(self: ref Self) -> int` | O(1) element count (`0 <= len <= int.max`) |
| `c[i]` / `c[i] = v` | Bounds-checked element place (traps out of bounds); value read requires `T: Copy`; replacement destroys displaced old element |
| `get(i)` / `get_mut(i)` | `Option[ref T]` / `Option[mut T]` (`None` for negative or `>= len`) |
| `view()` / `view_mut()` | `ref Slice[T]` / `mut Slice[T]` |
| `slice(start, end)` / `try_slice(start, end)` | End-exclusive sub-view (`0 <= start <= end <= len`); trap or `Result[..., SliceError]` |
| `split_at_mut(mid)` | Exclusive slice split at `0 <= mid <= len`. Out-of-range positions trap before either child is formed. |
| `get_pair_mut(first, second)` | Slice-only checked borrow of two elements. Returns `Some((mut T, mut T))` in argument order, or `None` for equal or out-of-range indices |
| `swap(left, right)` | Slice-only bounds-checked in-place exchange; equal valid indices are a no-op |
| `pop()` / `remove(i)` / `swap_remove(i)` | Owned extraction without allocation, cloning, or dropping the extracted element |
| `clear()` | Destroys elements in ascending order; preserves type/origin obligations |

### Disjoint slice access

`split_at_mut(mid)` returns the exclusive views of `[0, mid)` and
`[mid, len)` in that order. The endpoints are valid and produce an empty
child. The two views borrow the receiver's storage and can be used
simultaneously, including for zero-sized elements. Their public
[split guarantee](02-ownership-and-borrowing.md#public-disjoint-splits)
survives a checked call through an ordinary library wrapper.

```vero
fn mark_edges(xs: mut Slice[u8], mid: int) {
    let (left, right) = xs.split_at_mut(mid)
    if left.len() > 0 and right.len() > 0 {
        left[0] = 1
        right[0] = 2
    }
}
```

`get_pair_mut` checks bounds and distinct logical indices before granting
exclusive access. On `Some`, each child accesses only its own element
slot. On `None`, no child loan is formed. Neither operation allocates or
copies or moves elements. Ordinary dynamic-index borrowing does not gain
disjointness from an arbitrary inequality test.

### Stored keys and lookup queries

A map API can accept a short borrowed query independently of its stored key
representation. A lookup can tie its result to the entry's storage and leave the query
independent. A stored borrowed key retains its backing loan while it can be
used. An operation that may insert such a key requires its storage validity
even if the particular call finds a match.

An owned-key operation may probe using borrowed bytes and construct an owned
key on absence. The caller chooses that construction explicitly or selects a
library operation with a stated construction and allocation policy. When a borrowed query matches a stored key, their hashes must
agree. The equality and hash contract applies independently of the query's origin.

## Allocation policy: hosted convenience over recoverable primitives

Hosted operations and recoverable primitives have distinct signatures.
The operation chosen at the call site sets the failure policy.

| Hosted convenience (aborts on OOM) | Recoverable primitive (typed refusal, actual owner preserved) |
|---|---|
| `list.push(item)` -> `void` | `list.try_push(item)` -> `Result[void, alloc.PushError[T]]` |
| `list.reserve(n)` -> `void` | `list.try_reserve(n)` -> `Result[void, alloc.AllocationError]` |
| `list.extend_from_slice(xs)` -> `void` | `list.try_extend_from_slice(xs)` -> `Result[void, alloc.AllocationError]` |
| `Box[T].new(item)` -> `Box[T]` | `Box[T].try_new(item)` -> `Result[Box[T], (T, alloc.AllocationError)]` |
| `Text.from_view(v)` -> `Text` | `Text.try_from_view(v)` -> `Result[Text, alloc.AllocationError]` |
| `f"count={n}"` -> `Text` | `text.try_build(body)` -> `Result[Text, alloc.AllocationError]` |
| `x.clone()` -> `Self` | `x.try_clone()` -> `Result[Self, Self.Error]` |

### Allocation guarantees

- **Limits.** Collection counts and object byte extents are bounded by
  `int.max`, including logical counts of zero-sized elements. Preflight checks
  the count and layout before overflowing or allocating. Negative capacity
  requests violate a precondition and trap.
- **Hosted termination.** Allocation refusal and capacity overflow terminate
  without unwinding. Fatal interpolation stops at the first refusal without
  evaluating any later fields.
- **Recoverable refusal.** `try_*` growth reports allocation failure or
  `.CapacityOverflow` without allocating to report it. On refusal
  `try_push` preserves the receiver's contents, capacity, and existing loans.
  It returns the actual uninserted item with its loans. `Box.try_new`
  likewise returns the actual unaccepted item. Neither runs that item's
  destructor on refusal.
- **Insertion loans.** Successful `try_push` can retain both the old element
  loans and the inserted item's loans in the list. On `.Err` only the
  pre-call loans may remain in the list. The error carries the refused
  item's loans. The [published transfer contract](02-ownership-and-borrowing.md#outcome-conditioned-transfer-summaries)
  makes that distinction available to callers and wrappers.
- **Reservation.** `try_reserve(additional)` preserves contents and capacity
  on refusal. After success, appending up to the reserved capacity requires
  no further backing allocation.
- **Allocator ownership.** The owner carries the capability for allocation
  and matching deallocation. A freestanding API can use fixed storage or
  a supplied allocator without depending on a host heap.

## Single-threaded shared ownership and interior mutability

`Shared[T]` and `Weak[T]` are affine, single-thread reference-counted handles
requiring `T: 'static`. A strong handle keeps the referent alive. A weak
handle does not keep it alive. Retaining another strong handle is explicit
through `.share()`. `Shared` implements neither `Copy`, `Send`, nor
`Share`. `.as_ref()` lends a shared borrow. `.try_unwrap()` consumes a
strong handle and returns the value if uniquely held, or the actual handle on
refusal. Construction follows the hosted and recoverable allocation policies.

`BorrowCell[T]` checks access at runtime. Multiple shared guards or one
exclusive guard may coexist. `.try_borrow()` and `.try_borrow_mut()` report
conflict as a typed error. `.borrow()` and `.borrow_mut()` trap on conflict.
Guard lifetimes are bounded by a borrow of the cell, and disposing of the
guard releases its runtime access. The cell is not `Share`. It can transfer
threads when `T: Send` and no guards remain live. See
[Chapter 8](08-concurrency-and-compute.md) for cross-thread storage and access.

The [standard library reference](../stdlib.md) owns full API signatures and
naming conventions.
