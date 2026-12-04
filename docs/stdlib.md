# Vero V2 standard library

This document specifies library interfaces, observable behavior, and costs.
The [language specification](spec/README.md) defines the ownership, evaluation,
and completion rules these interfaces use. Examples use V2 specification syntax.

## Naming and API conventions

Let context carry what it can and put the rest in the name. Rob Pike's
“minimum-length but maximum-information names” is a useful test. Use `i`
in a short indexed loop and `T` in a generic signature. Use `byte_offset`
where the unit would otherwise be unclear. Read the name at an ordinary
call site with the module or receiver included. [Pike's notes](https://www.cs.princeton.edu/courses/archive/fall2000/cs217/pike.html)

Use `snake_case` for modules, functions, methods, fields, and bindings.
Use `UpperCamelCase` for named types, traits, and variants. These are
style conventions.

- Use the caller's vocabulary. `map.get(key)` already identifies the
  collection. Give analogous operations the same name, argument order,
  ownership policy, and meaning of absence or refusal where possible.
- Name consequential differences. `get` borrows an optional result
  and `get_mut` grants exclusive access. An eager input and a factory
  called on a miss have different cost and effect contracts.
- Use `try_*` for an explicitly recoverable alternative to a plain or
  hosted convenience. Returning `Result` alone does not require the prefix.
- Specify what survives error. For example, `write_all` promises complete
  acceptance on success. Flush, durability, and a retry position require
  their own guarantees.

Review an API beside its closest sibling, at a normal call site, and in
a failure or refactor case.

## `std.collections`

### `List`, `Slice`, and `Box`

- `List[T]` owns contiguous, initialized elements. `new()` allocates
  nothing. `len()` is O(1), and `view()` / `view_mut()` borrow the
  current span. `pop`, `remove`, and `swap_remove` transfer the
  extracted element. `remove` preserves the order of the remaining
  elements. `swap_remove` fills the vacated slot with the last element
  when there is one to move. `clear` destroys elements in ascending
  index order and keeps capacity.
- `Slice[T]` is a contiguous, unsized referent. `ref['a] Slice[T]` and
  `mut['a] Slice[T]` carry an `int` length and borrow the elements.
  Indexing traps outside `0..len`. Value reads require `Copy`.
  `get` and `get_mut` return `None` for invalid indices.
  `slice` and `try_slice` take end-exclusive bounds and trap or
  report `SliceError` on invalid bounds.
- `split_at_mut(mid)` requires `0 <= mid <= len` and gives two
  disjoint views of `0..mid` and `mid..len`. `get_pair_mut(i, j)`
  returns two distinct exclusive slots in argument order, or `None`
  for equal or invalid indices. Both distinguish logical slots even for
  zero-sized elements. The public split guarantees survive wrapper calls.
- `Box[T]` owns a payload and allows unsized referents. `as_ref()`
  and `as_mut()` borrow the payload. `into_inner()` transfers it out
  and releases the backing. Construction and extraction by value require
  `T: Sized`.

### Allocation and refusal

Hosted `push`, `reserve`, `extend_from_slice`, and `Box.new` abort
without unwinding on OOM. Count or layout overflow traps after preflight.
The corresponding `try_*` operations report typed refusal, including
`.CapacityOverflow` for a count or storage extent beyond `int.max`.
Negative reserve requests violate a precondition.

- `try_push(item)` returns `Result[void, alloc.PushError[T]]`.
  `Box.try_new(item)` returns `Result[Box[T], (T, alloc.AllocationError)]`.
  A refusal preserves the actual acquired item and its embedded loans.
- `try_reserve(additional)` and `try_extend_from_slice(xs)` return
  `Result[void, alloc.AllocationError]`. Extending from a slice requires
  `T: Copy`. On refusal, contents and capacity remain unchanged.
  `try_push` gives the same unchanged-list guarantee. Error construction
  needs no allocation. A successful reserve covers the requested additional
  insertions without further backing allocation.
- Standard collection `TryClone` routes report allocation refusal
  without aborting or allocating an error. Any element operation must
  satisfy the same ceiling for the library to offer that guarantee.
  Ordinary hosted `Clone` may allocate. See [allocation policy](spec/03-data-and-containers.md#allocation-policy-hosted-convenience-over-recoverable-primitives).

### `Map` and `ByteMap`

`Map[K, V, H = DefaultHasher]` owns keys and values and uses `K: Hash + Equal`
for lookup. `ByteMap[V, H = DefaultHasher]` owns `Bytes` keys and compares
and hashes their byte sequences. A borrowed-key `Map` retains the backing
of any key it stores.

- `Map.get` and `get_mut` query with `ref K`. The corresponding
  `ByteMap` operations accept a `ByteView['query]`. On a hit they return
  `Option[ref['a] V]` or `Option[mut['a] V]` with the receiver's borrow
  origin `'a`. The query's temporary loan is independent. Lookup retains
  no query in the result or the map and performs no insertion or key copying.
  Hashes and equality must agree for an equivalent stored key and query.
- `insert(key, value) -> Option[V]` takes a key of the stored type and
  acquires the value. A miss inserts both and returns `None`. A hit keeps
  the stored key, disposes of the incoming key, and returns the displaced
  value. The input key must meet the map's storage requirements even on a hit.
  To insert into `ByteMap` from a view, explicitly construct an owned key.
- `try_insert` returns `Result[Option[V], InsertError[K, V]]` with
  the same success contract. The error contains the actual uninserted
  key, the actual uninserted value, and the allocation error.
  For `ByteMap`, the error key type is `Bytes`. The map's
  entries and capacity remain unchanged on refusal. Refusal reporting
  requires no allocation. The hosted form uses the same preflight and
  allocation policy as `List.push`.

## `std.text`

`Bytes`, `ByteView['a]`, and `ByteViewMut['a]` are aliases for
`List[u8]`, `ref['a] Slice[u8]`, and `mut['a] Slice[u8]`.
The [text and byte rules](spec/07-numerics-and-text.md#bytes-and-validated-utf-8-text)
define literal types and the UTF-8 invariant.

- `TextView.validate['a](bytes: ByteView['a]) -> Result[TextView['a], Utf8Error]`
  scans the view without allocating or copying. `slice(start, end)` traps
  on invalid bounds or a split UTF-8 scalar. `try_slice` reports the same
  precondition failure as `SliceError`. Successful slicing and conversion
  to a byte view preserve the backing loan.
- `Text.new()` and `Text.from_static(TextView['static])` allocate nothing.
  `from_view` copies into owned storage with hosted allocation.
  `try_from_view` reports allocation refusal. `from_bytes` validates and
  freezes an owned `Bytes`, returning the actual buffer in its error on
  invalid UTF-8 or allocation refusal.
- `Text.share()` and `Text.clone()` explicitly retain shared backing in
  O(1) without copying bytes. Empty and static backing need no refcount
  traffic. `range` and `try_range` give an owned subrange with the same
  backing and the view slicing checks. `compact` and `try_compact` make
  an independent copy. `try_into_bytes(self) -> Result[Bytes, Self]`
  recovers the existing buffer only for unique, full-span owned backing.
  Otherwise it returns the actual `Text`.
- `TextBuilder.new()` starts empty without allocation. `from_bytes`
  validates and takes over a buffer, returning it on invalid UTF-8.
  `reserve` and `append` have recoverable `try_*` counterparts.
  `append_within` and `try_append_within` append a copy of the specified
  scalar-aligned byte range already in the builder, including if backing
  moves during growth. The fallible form distinguishes a range error
  from allocation refusal. Refusal leaves content and capacity unchanged.
  `into_bytes` transfers the buffer. `freeze` yields an immutable `Text`
  with hosted allocation policy, and `try_freeze` returns the actual
  builder on refusal. `text.try_build(body)` builds and freezes with
  recoverable allocation and returns `Result[Text, AllocationError]`.

### Presentation

```vero
pub trait TextSink {
    type Error: Sized
    fn write_text(self: mut Self, text: TextView) -> Result[void, Self.Error]
}

pub trait Display {
    fn display[S: TextSink](self: ref Self, sink: mut S) -> Result[void, S.Error]
}
```

`Display` and `TextSink` are defined in `std.fmt`. The sink borrows
each fragment for the call. The formatter returns the actual sink error
at first refusal and performs no retry. `TextBuilder` implements
`TextSink` with `AllocationError` via `try_append`. Standard `Text`
and `TextView` emit exact UTF-8. Integers emit decimal without padding
or a newline. Booleans emit `true` or `false`. `Display` makes no
general allocation, purity, repeatability, or column-width promise.

`fmt.hex(value: u64, min_digits: u8 = 1)` stores the scalars by value.
Its `Display` emits at least one lowercase hexadecimal digit without
a prefix. Leading zeros reach the requested minimum, and significant
digits are never truncated. Zero requests no padding. Construction
and rendering allocate no heap storage and use bounded scratch independent
of padding. Fragment boundaries are unspecified. `fmt.bytes(view)`
presents raw bytes as `b"..."` with hex escapes. `Debug` is the
diagnostic stream contract for `io.Write` described in [Chapter 5](spec/05-generics-and-traits.md#closed-structural-derives).

### Printing

```vero
fn print_to[W: io.Write, ...T: fmt.Display](
    writer: mut W, values: ...ref T, sep: TextView = " ", end: TextView = "\n",
) -> Result[void, W.Error]
```

`print` selects stdout. `print_or_exit` selects stdout and exits on
refusal. All three use the same shared pack and named-only options.
Prepare every argument in written order before rendering. Render left
to right, emitting `sep` between values and `end` on success, including
for an empty pack.

`print_to` adapts every nonempty fragment to one `Write.write_all`
request of its exact bytes, even when the writer also supports
`TextSink`. The adapter needs no assembly allocation, erased dispatch,
or flush. Neither a fragment loan nor the adapter's writer reborrow
survives the call. The first refusal stops rendering and returns the
actual sink error. The caller keeps the updated writer. Accepted
output may end inside a UTF-8 scalar. For resumable delivery, encode
once and track exact progress over those bytes.

## `std.io`

```vero
pub trait Write {
    type Error: Sized
    fn write_all(self: mut Self, input: ByteView) -> Result[void, Self.Error]
}

pub trait Output: Write {
    fn flush(self: mut Self) -> Result[void, Self.Error]
}

pub trait ProgressWrite {
    type Error: Sized
    fn write_some(self: mut Self, input: ByteView) -> (int, Result[void, Self.Error])
}

pub enum WriteStop[E] { Sink(E), NoProgress }
pub struct WriteFailure[E] { pub accepted: int, pub cause: WriteStop[E] }

pub fn write_all_progress[W: ProgressWrite](writer: mut W, input: ByteView)
    -> Result[void, WriteFailure[W.Error]]
```

`Write.write_all` promises acceptance of the whole request on success.
On error it can leave some or all bytes accepted without a progress count.
`Output.flush` explicitly advances buffered output according to the
writer's completion contract. Neither acceptance nor flush guarantees
durability. Fresh request loans end with the call, including loans in
writer state and errors. An error may retain independent state permitted
by its type.

### Exact write progress

`write_some` reports the exact contiguous prefix accepted from this
offer, from zero through its length. Success can be short. Failure
can accept any prefix, including the entire offer. Draining earlier
buffered data contributes nothing to the new request count. Acceptance
can mean buffering in the logical writer.

`write_all_progress` skips empty requests and keeps offering the
unaccepted suffix after positive short success. An out-of-range
count traps before use as a cursor. On the first sink error it returns
the cumulative accepted prefix and the actual error, even when the last
offer was fully accepted. Zero progress on a nonempty offer with `Ok`
returns `.NoProgress`. These operations perform no flush or rollback.
When the writer permits retry, continue from its actual state with
only the unaccepted suffix. A fully accepted request can still require
separate error handling and completion.

### Files and standard streams

- `read_file(path: ByteView, max_bytes: int) -> Result[Bytes, IoError]`
  takes Unix path bytes without normalization. A text path can pass
  `.as_bytes()`. After argument preparation it rejects a negative or
  unaddressable limit with `.TooLarge`, then embedded NUL with
  `.InvalidPath`, before opening. It reads up to the limit and at most
  one detection byte. Exactly the limit is allowed. Excess returns
  `.TooLarge`. Open and read failures return `.Open` and `.Read`.
  The result retains no path loan and failure returns no partial owner.
  `read_stdin(max_bytes)` applies the same limit and partial-owner rule.
- `stdin()` returns a handle to process input. `read_into(buffer: mut Slice[u8])`
  uses initialized storage and returns `Result[int, IoError]`. Success
  replaces only the reported prefix and can be short. Zero means EOF
  on a nonempty offer. An empty offer returns zero without I/O.
  Interrupted reads are retried. Other host read failures return `.Read`.
  The handle retains no buffer loan. Dropping it does not close process stdin.
- `stdout()` and `stderr()` provide `Write`. Success means acceptance
  by the host stream. Vero keeps no pending standard-stream buffer for
  exit cleanup. OS buffering can still occur. Buffering across calls in
  Vero uses an explicit writer.
- `write_i64` and `write_u64` each take a writer and one integer.
  They call `write_all` once with unpadded decimal bytes, with no
  plus sign or newline. They use no heap allocation, do no flush or
  retry, and return the sink's actual error.

## `std.compute` and `std.gpu`

The [core compute contract](spec/08-concurrency-and-compute.md) governs
placement proofs and quiescence. `compute.Target` selects `.Cpu`,
`.Gpu(g)`, or `.Tensor(t)`. Explicit placement never falls back to
CPU. A selected accelerator must support the operation and its
numerical policy. Tensor backends may use their own operation set.
Logical order and result residency are defined by each operation.

### Storage and views

`Buffer[T, Space]` owns contiguous host or device storage.
`Tensor[T, Rank, Space]` owns shaped storage with validated layout.
Device owners record their device identity. `Span` and
`Tile[T, R, C, Space, Access]` represent bounded access to validated
layouts. Their loans preserve the backing origin and address space.
`Read` grants shared reads and `Write` grants the checked write
footprint. A host device handle grants no direct host reference to
the payload. Workgroup and lane-local views remain inside their
execution region.

`Index[N]` is a checked index guaranteed to be in `0..N`. A validated
`Tile[T, R, C, Space, Access]` accepts an `Index[R]` row and an `Index[C]`
column as `tile[row, col]`. This indexing has no bounds trap and is allowed
inside `portable fn` subject to the tile's access and address-space rules.

### Mapping to a host result

`compute.map_to_host(on, input, transform)` takes a host
`ref Slice[T]` and a shared `portable fn(T) -> U`. It returns
`Result[List[U], ComputeError]`. The input is unchanged. On success
the independently owned list has one value per input index, in input
order, with value `transform(input[i])`. Calls may run out of order and
must have no observable cross-element effects. `T: Copy + Transfer`,
`U: Transfer`, and the callable environment must satisfy `Transfer`
through its public contract. Results transfer into the list. For
example, the [opaque scale callback](spec/08-concurrency-and-compute.md#memory-spaces-and-transfer)
publishes both the ceiling and the environment proof. These bounds
apply even to `.Cpu`.

The host-result routes in this section may allocate output, scratch,
and staging. On an accelerator they stage values into backend-owned
storage and secure staging, environments, and result storage before
admission. The accelerator and its transfers never borrow caller
storage. Success publishes a complete host result free of outstanding
access. Errors publish no partial result and retain no caller loan.
After an observation error, the backend must still protect any
storage possibly in flight.

Reject unsupported placement when known statically and return typed
refusal when known only at runtime. Eligibility applies to empty inputs
as well. Eligible empty input produces an empty list with no element calls.
No dispatch or device health probe is required for an otherwise eligible
empty input.

### Pairwise floating-point sum

`compute.map_reduce(on, input, transform, .PairwiseSum)` returns a host
`Result[F, ComputeError]`. The input is a borrowed host `ref Slice[T]`
with `T: Copy + Transfer`. The callback is a transferable shared
`portable fn(T) -> F`, where `F` is `f32` or `f64`. Map leaves in
slice-relative index order. At each level add adjacent pairs
`(0, 1), (2, 3), …` with the lower index on the left. Carry an unpaired
last node unchanged. Repeat until one node remains. Empty input yields
positive zero with no callback. A singleton yields its mapped value
without addition.

Each addition rounds to nearest with ties to even in `F`. Signed zero
and gradual underflow follow the scalar contract. Fusion must preserve
the transform's rounding and every node's rounding. The implementation
may evaluate independent subtrees and use scratch. Chunking must
preserve the logical tree. Apply the host-result staging and completion
rules above. An unsupported strict path refuses even on empty input.
`.WrappingSum` may regroup integer additions modulo the result width.

### Byte histogram

`compute.histogram_u8(on, input: ByteView) -> Result[Array[int, 256], ComputeError]`
counts exactly the occurrences of byte `k` in bin `k`. Each count is
nonnegative and fits `int` because their sum is the view's length.
Implementations can merge private histograms or update atomic bins.
Counts cannot wrap or saturate. A path with narrower counters must
prove sufficient width for each partial count and merge, or refuse
before dispatch.

Use the same host-result admission and completion rules. Staging
copies exactly the view's bytes. Eligible empty input yields 256 zeros
without requiring a launch. No partial bins are returned on failure.

### GPU tiled transpose

```vero
kernel[gpu.workgroup] fn transpose_tile(
    b: gpu.Block[16, 16],
    src: Tile[u32, 16, 16, Device, Read],
    dst: Tile[u32, 16, 16, Device, Write],
) {
    let pending = b.stage[17](portable fn[src](r: Index[16], c: Index[16]) {
        src[r, c]
    })
    let tile = b.barrier(pending)
    b.write(dst, portable fn[tile](r: Index[16], c: Index[16]) {
        tile[c, r]
    })
}
```

`stage[17]` uses padded workgroup storage and yields a pending tile.
`barrier` consumes its readiness token and makes the staged values
visible to the workgroup. Its participation must independently be
uniform. These callbacks capture views already addressable on the
device.

`TileGrid[16, 16].transpose(rows, cols, len)` validates nonnegative
extents, representable product equal to `len`, and exact tiling without
tails. The source is row-major `rows × cols` and the destination is
row-major `cols × rows`. Source tile `(tr, tc)` writes destination
tile `(tc, tr)`. Cell `(i, j)` within the source tile goes to
`(j, i)` within that destination tile. Strides come from the validated
layouts, including on rectangular grids. Tile count and element count
are separate. Submission checks device identities, lengths, layouts,
and disjoint destination footprints before admission.

### Owned submission and dependent passes

`g.submit_tiles_async(grid, transpose_tile, src, dst)` acquires both
device buffers. A pre-admission error of the same-element-type route
contains `RefusedTiles[T] { src, dst, error }` with the actual unchanged
handles. Device health and suitability for retry depend on the cause.

Once enqueue might have succeeded, return an observation ticket.
The queue secures both owners before any possible access.
`job.wait()` consumes the ticket and waits for its own job.
Success returns the destination after valid completion and quiescence.
The source is reclaimed according to the queue's completion contract.
Execution or observation error yields `ComputeError` without a
buffer for immediate reuse. Dropping a ticket abandons observation
without waiting or cancelling. Reclamation requires a fence or
equivalent proof even across device loss.

An owned job may hold buffers and scratch across dependent passes.
Each dispatch dependency must establish write visibility and order
conflicting reads and writes. Later work may start before host
observation of an earlier pass only if the dependency and safety
proofs hold even when that pass fails. If safety depends on earlier
success, establish it before proceeding. A final fence or the final
pass's status alone cannot certify valid outputs from all passes.
If no pass could have been admitted, refusal returns unchanged
owners. A later enqueue failure after possible admission returns a
ticket and preserves storage protection for the whole job. A borrowed
submission instead owes the lexical scope drain before caller storage
can be reused.
