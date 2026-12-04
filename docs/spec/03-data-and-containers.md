# 3. Data, Containers, and Allocation Policy

## Nominal and structural data

- **Structs:** Named fields, destroyed in declaration order. Field initializers evaluate in written source order.
- **Enums:** Unit, positional, or named-field variants (`Empty`, `One(T)`, `Named { item: T }`). Active payloads destroy in declaration order.
- **Tuples:** Structural products `(A, B)`, singleton `(x,)`, empty `()` (= `void`). Access via decimal positional selectors `pair.0`, `nested.0.1` (left-associative; lexical floats never swallow chained tuple selectors).
- **Type aliases:** Transparent (`pub type Bytes = List[u8]`), preserving bounds, visibility, `Copy`, and cleanup. Recursive data requires nominal identity (`struct`/`enum`) with finite inline layout via `Box`, `List`, or references.
- **Fixed arrays:** `Array[T, N]` owns `N` inline initialized elements (`N: int`, nonnegative const). `[a, b, c]` evaluates left-to-right; `[v; N]` evaluates `v` once and requires `T: Copy` even when `N == 0`. `Array.from_fn(f)` and `Array.try_from_fn(f)` initialize indices `0..N` in order; on failure `try_from_fn` destroys the initialized prefix in ascending order before cleaning `f`.

## Ordinary containers and views

- `Slice[T]` is an unsized contiguous view referent; `ref[a] Slice[T]` and `mut[a] Slice[T]` carry a pointer and `int` length (`0 <= len <= int.max`).
- `List[T]` is an affine contiguous growable owner. `List[T].new()` is empty and allocation-free (no `T: Copy` required). Elements destroy in ascending index order before backing storage is released.
- `Box[T]` owns one heap-allocated value (supporting unsized referents `T` such as `dyn Trait`; construction and `into_inner` require `T: Sized`). `.as_ref()` / `.as_mut()` borrow the payload explicitly; there is no automatic Box deref-coercion for owning extraction.
- Standard byte aliases: `type Bytes = List[u8]`, `type ByteView[origin a] = ref[a] Slice[u8]`, `type ByteViewMut[origin a] = mut[a] Slice[u8]`.

### Core container operations

| Operation | Contract |
|---|---|
| `List[T].new()` | Empty owner; zero allocation |
| `len(self: ref Self) -> int` | O(1) element count (`0 <= len <= int.max`) |
| `c[i]` / `c[i] = v` | Bounds-checked element place (traps out of bounds); value read requires `T: Copy`; replacement destroys displaced old element |
| `get(i)` / `get_mut(i)` | `Option[ref T]` / `Option[mut T]` (`None` for negative or `>= len`) |
| `view()` / `view_mut()` | `ref Slice[T]` / `mut Slice[T]` |
| `slice(start, end)` / `try_slice(start, end)` | End-exclusive sub-view (`0 <= start <= end <= len`); trap or `Result[..., SliceError]` |
| `split_at_mut(mid)` | Disjoint `(mut Slice[T], mut Slice[T])` for safe simultaneous mutation |
| `get_pair_mut(first, second)` | Slice-only checked borrow of two elements. Returns `Some((mut T, mut T))` in argument order, or `None` for equal or out-of-range indices |
| `swap(left, right)` | Slice-only bounds-checked in-place exchange; equal valid indices are a no-op |
| `pop()` / `remove(i)` / `swap_remove(i)` | Owned extraction without allocation, cloning, or dropping the extracted element |
| `clear()` | Destroys elements in ascending order; preserves type/origin obligations |

`get_pair_mut` borrows two logically distinct element slots of one slice,
including for zero-sized elements. It changes no element and needs no
allocation, copy, or move of `T`. A successful pair borrows the receiver's
storage; neither child can be used to access the other's slot. `None` carries
no loan. This is a checked library operation, not a general rule that an
integer inequality makes two indexed borrow expressions disjoint. See the
[trip example](../../examples/route-query/README.md#move-a-bike-between-stops).

### Stored keys and lookup queries

A map API can accept a short borrowed query independently of its stored key
representation. A lookup returning a reference to an existing entry borrows
that entry, not the query. Inserting a borrowed key is different: the stored
key retains its backing loan for as long as it can be used. An operation that
may insert such a key must require its storage validity even if this particular
call would find a match.

An owned-key operation may probe using borrowed bytes and construct an owned
key on absence. The caller chooses that construction explicitly or selects a
library operation with a stated construction and allocation policy. It is not
an implicit copy or lifetime extension triggered by a failed borrow check.
A borrowed query used for hashing must agree with the stored-key equality and
hash; neither relation follows from the query's lifetime. This does not select
a standard map type or entry API. See the
[log summary across files](../../examples/README.md#combine-several-log-files).

## Allocation policy: hosted convenience over recoverable primitives

Vero separates **everyday hosted convenience** from **recoverable systems allocation**, without ambient modes or hidden flags that change return types:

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

1. **Hosted termination:** Hosted conveniences abort without unwinding on OOM; capacity overflow (`> int.max` elements or layout bytes) and negative reserve counts are defined traps. Fatal interpolation stops at the first allocation refusal without running later field expressions.
2. **Actual-owner recovery:** `try_push` and `Box.try_new` acquire `item` once; on `.OutOfMemory` or `.CapacityOverflow` they return the **actual uninserted `item`** (preserving all embedded loans and avoiding `item`'s `Drop`) without allocating to report the error.
3. **Reservation preflight:** `try_reserve(additional)` checks count/layout limits (including zero-sized element counts bounded by `int.max`) before growing. On refusal, existing contents and capacity are unchanged. Successful reservation guarantees subsequent `push`/`try_push` up to that capacity will not perform another backing allocation.
4. **No allocator parameter spam & freestanding readiness:** Allocator policy belongs to owner construction, not every intermediate function signature. Freestanding and future custom-allocator/arena constructors bind allocator capability to the owner at construction while keeping fixed-capacity containers (`Array`, slices, `FixedList`) and `try_*` APIs free of any host heap requirement.

## Single-threaded shared ownership and interior mutability

For graphs, caches, and explicit shared state on a single thread (see [chapter 8](08-concurrency-and-compute.md) for cross-thread `Arc`, `Mutex`, and `Atomic`):

- **`Shared[T]` / `Weak[T]`:** Affine, single-thread reference-counted shared ownership (`T: origin static`). Retaining another handle is explicit via `.share()`; `Shared` is never `Copy`, `Send`, or `Share`. `.as_ref()` borrows `ref T`; `.try_unwrap(self)` returns `Result[T, Self]` when uniquely held. `Shared[T].new(v)` / `Shared[T].try_new(v)` follow the allocation policy above.
- **`BorrowCell[T]`:** Checked single-thread interior mutability (`!Share`; `Send` if `T: Send` when no guards are live). `.try_borrow(self: ref Self) -> Result[CellRef[T], BorrowError]` and `.try_borrow_mut(self: ref Self) -> Result[CellMut[T], BorrowError]` enforce Rust-style runtime exclusivity (with `.borrow()` / `.borrow_mut()` trapping conveniences). Guards borrow the cell statically so they cannot outlive it, and never confer cross-thread access.
