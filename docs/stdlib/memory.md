# Memory and foreign interfaces

[Standard library](README.md) · [`std.ffi`](#stdffi) · [`std.mem`](#stdmem)

## `std.ffi`

`std.ffi` exports `Ptr[T]`, `MutPtr[T]`, and `CVoid`. `CVoid` is the
opaque C `void` pointee. It has no size or constructible values, and
pointers to it cannot be dereferenced. `Ptr[CVoid]` maps to
`const void *` and `MutPtr[CVoid]` to `void *`. `std.ffi` also exports `CChar`,
`CInt`, `CUInt`, `CLong`, `CULong`, and `CSize` as integer aliases for
the target C types `char`, `int`, `unsigned int`, `long`, `unsigned long`,
and `size_t`, respectively. See
[C ABI mapping](../spec/09-representation-and-tooling.md#foreign-interfaces).

## `std.mem`

`std.mem` also exports the raw pointer types from [`std.ffi`](#stdffi).

### Box

`Box[T]` owns one separately allocated value, including an erased value
when the [interface permits it](../spec/06-callables-and-erasure.md).
`std.collections.Box` names the same type.

```vero
fn Box.new(take value: T) -> Box[T] ! AllocationError
fn Box.new_recover(take value: T) -> Box[T] ! (AllocationError, T)
accessor always inspect(self) -> read T
```

`Box.new` drops the input before returning refusal. Use `new_recover`
to get that exact value back for retry. Zero-sized values need no
allocation but still run their destructor. Erasing a box does not copy
or reallocate the payload.

For a concrete box, `with value = b.inspect()` borrows the payload as
`T`. Use this when the box and payload provide the same method. For
`b: Box[Text]`, [`b.try_clone()?`](core.md#core-traits) produces another `Box[Text]`.
`b.clone()` calls the payload method and returns `Text`, retaining its
immutable storage without allocating a box.

### Raw pointer operations

Pass arguments to raw pointer methods positionally.

```vero
fn Ptr.null() -> Ptr[T]
fn MutPtr.null() -> MutPtr[T]
fn Ptr.is_null(self) -> bool
fn MutPtr.is_null(self) -> bool
fn Ptr.cast.[U](self) -> Ptr[U]
fn MutPtr.cast.[U](self) -> MutPtr[U]
fn MutPtr.as_ptr(self) -> Ptr[T]
```

These address operations are safe and do not access pointee storage.
Casts and `as_ptr` preserve address and provenance, including null.

```vero
unsafe fn Ptr.read_volatile(self) -> T
unsafe fn MutPtr.read_volatile(self) -> T
unsafe fn MutPtr.write_volatile(self, value: T) -> void
```

Volatile reads and writes dereference the pointer. They require `T: Copy`,
an `unsafe` block and the [raw access preconditions](../spec/09-representation-and-tooling.md#unsafe-operations).
Each performs one volatile access of a `T` at its natural width and alignment
without changing initialization state, for device-register style MMIO.
Volatile accesses are not elided, merged, or reordered relative to other
volatile accesses; they provide no thread synchronization or device
completion guarantee.

### Raw span access

`view [T].as_ptr(self) -> Ptr[T]` and
`view mut [T].as_mut_ptr(mut self) -> MutPtr[T]` return raw addresses in
constant time. For an empty view they may return null or a
non-dereferenceable sentinel or end address. See the
[foreign caller obligations](../spec/09-representation-and-tooling.md#foreign-interfaces)
for non-null requirements and retained addresses.

```vero
unsafe fn Ptr.from_raw_parts[Owner](owner: Owner, ptr: Ptr[T], len: int) -> view [T] from owner
unsafe fn MutPtr.from_raw_parts[Owner](mut owner: Owner, ptr: MutPtr[T], len: int) -> view mut [T] from owner
unsafe fn Ptr.from_static_raw_parts(ptr: Ptr[T], len: int) -> view [T]
```

These constructors take constant time. The owner-backed forms get their
shared or exclusive backing loan from `owner`, respectively. The static
form needs no owner and returns a program-long shared view. Its caller
guarantees initialized, immutable storage for the entire program under the
[raw view preconditions](../spec/09-representation-and-tooling.md#unsafe-operations).

### Arena

```vero
fn new(capacity: int) -> Arena ! AllocationError
fn alloc[T](self, take value: T) -> ArenaVal[T] ! AllocationError from self
fn alloc_recover[T](self, take value: T) -> ArenaVal[T] ! (AllocationError, T) from self
fn reset(mut self) -> void
```

`Arena.new` reserves a scoped bump region of the given capacity in
bytes. A negative capacity traps. If the region cannot be reserved,
`new` returns `AllocationError.Refused`. Allocation through the shared
receiver claims fresh aligned storage without invalidating previous
allocations. `ArenaVal[T]` is an affine owner with direct field access
to its payload and a dependency on the arena. A move transfers the
cleanup obligation. If the payload has trivial destruction, so does
`ArenaVal[T]`. The arena loan then ends at last use, allowing reset
without an explicit drop once derived views and outstanding operations
also finish. If the payload needs destruction, the loan lasts through
lexical cleanup or explicit `drop(take x)`, which destroys it exactly
once. Reset and arena destruction reclaim the region in constant time
after all dependent loans and admitted operations end. If an item does
not fit, the cursor stays put. `alloc` drops the input and reports
`AllocationError.Refused`; `alloc_recover` returns the input with the error.

### Pool

```vero
fn new() -> Pool[T]
fn len(self) -> int
fn is_empty(self) -> bool
fn clear(mut self) -> void
fn capacity(self) -> int
fn with_capacity(capacity: int) -> Pool[T] ! AllocationError
fn reserve(mut self, additional: int) -> void ! AllocationError
fn insert(mut self, take item: T) -> Id[T] ! PoolError
fn insert_recover(mut self, take item: T) -> Id[T] ! (PoolError, T)
fn get(self, id: Id[T]) -> Option[PoolView[T]] from self
accessor inspect(self, id: Id[T]) -> read T
accessor entry(mut self, id: Id[T]) -> mut T
fn remove(mut self, id: Id[T]) -> Option[T]
```

[Capacity](collections.md#collection-capacity) includes reusable slots but excludes
permanently retired slots. Growth preserves all live tokens and never
revives stale ones. A positive reservation that exceeds the safe token
budget returns `AllocationError.Refused`. Insertion distinguishes
`PoolError.Exhausted` from `PoolError.Allocation`. Both leave the pool
unchanged. `insert` drops a rejected item; `insert_recover` returns it
with the error.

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
`Id[T]` and does not widen the 32-bit token.
