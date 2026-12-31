# SIMD and device compute

[Standard library](README.md) · [`std.simd`](#stdsimd) · [`std.compute` and `std.gpu`](#stdcompute-and-stdgpu)

## `std.simd`

`Real` is a sealed bound for `f32`, `f64` and SIMD vectors of those
lanes. A `T: Real` caller can pass `T` to code requiring `Add`, `Sub`,
`Mul`, `Div` or `Neg`. These operations specialize to scalar or lane
arithmetic without authorizing reassociation or relaxed rounding.

```vero,check
fn square[T: Real](x: T) -> T { return x * x }
fn main() { assert(square(2.0) == 4.0) }
```

`Simd[T, N]` is an inline value with `T: SimdLane` and compile-time
`1 <= N <= 64`. For `N == 1`, `Simd[T, 1]` is `T` and `Mask[1]` is `bool`.
The sealed lane trait, representation, and arithmetic follow
[portable SIMD](../spec/07-numerics-and-text.md#portable-simd). It is
`Copy`, `Transfer`, and `Zeroable`. `Mask[N]` is a `Copy` value
with one boolean per lane.

`Simd[T, N]` supports the same homogeneous `std.ops` arithmetic and bit
traits as `T`. All lanes support `Add`, `Sub`, `Mul` and `Div`. Signed
integers and floats also support `Neg`. Only integers support `Rem`,
`BitAnd`, `BitOr`, `BitXor`, `BitNot`, `Shl` and `Shr`. The same checked
arithmetic applies through a trait call. Vector comparisons return
`Mask[N]`; they do not implement `Equal`, `PartialOrder` or `Order`.

`Mask[N]` supports lane-wise `&`, `|`, `^`, and `~` and these operations:

```vero
fn Mask.from(lanes: Array[bool, N]) -> Mask[N]
fn Mask.prefix(count: int) -> Mask[N]
fn select(self, if_true: Simd[T, N], if_false: Simd[T, N]) -> Simd[T, N]
fn any(self) -> bool
fn all(self) -> bool
fn count(self) -> int
fn first(self) -> Option[Index[N]]
fn to_bits(self) -> u64
fn extract(self, index: Index[N]) -> bool
```

`Mask.prefix(count)` enables lanes `0..count` (clamped to `0..=N`). `select`
chooses `if_true` or `if_false` lane by lane and accepts a scalar `T` for
either or both operands when `T` matches the vector lane type. Both arguments
are evaluated: `(v != 0).select(100 / v, 0)` still traps on a zero integer
lane. Select safe divisors **before** dividing. `any` tests
whether at least one lane is true; `all` requires every lane; `count` returns
the number of true lanes; `first` returns the lowest true lane index or
`None`. `extract` reads one lane. `to_bits` sets bit `i` for each true lane
`i`, with lane zero in the least significant bit.

Integer vectors provide [wrapping arithmetic and `count_ones`](core.md#numeric-methods)
lane by lane. Binary operators (`+`, `-`, `*`, `/`, `%`, `&`, `|`, `^`, `<<`,
`>>`, `==`, `!=`, `<`, `<=`, `>`, `>=`) broadcast a scalar of the exact lane
type `T` on either side of a vector. Compound assignments require a vector
destination and `wrapping_*` methods a vector receiver; both can broadcast
the right operand. Lane comparisons return `Mask[N]`.
These operations take O(N) work and allocate no storage on the heap.

```vero
fn splat(value: T) -> Simd[T, N]
fn from(lanes: Array[T, N]) -> Simd[T, N]
fn to_array(self) -> Array[T, N]
fn widen[D](self) -> Simd[D, N]
fn exact[D](self) -> Simd[D, N] ! NumericError
fn round_to[D](self) -> Simd[D, N]
fn floor(self) -> Simd[T, N]        # f32 / f64 lanes
fn ceil(self) -> Simd[T, N]         # f32 / f64 lanes
fn round(self) -> Simd[T, N]        # f32 / f64 lanes
fn trunc(self) -> Simd[T, N]        # f32 / f64 lanes
fn extract(self, lane: Index[N]) -> T
fn replace(self, lane: Index[N], value: T) -> Simd[T, N]
fn reduce_sum(self) -> T
fn reduce_wrapping_sum(self) -> T
fn reduce_min(self) -> T
fn reduce_max(self) -> T

fn load(src: [T], base: int) -> Simd[T, N]
fn store(self, mut dst: [T], base: int) -> void
fn load_or(src: [T], base: int, fill: T) -> Simd[T, N]
fn load_partial(src: [T], base: int, fill: T) -> (Simd[T, N], Mask[N])
fn masked_load(src: [T], base: int, mask: Mask[N],
    fallback: Simd[T, N]) -> Simd[T, N]
fn masked_store(self, mut dst: [T], base: int, mask: Mask[N]) -> void

const fn preferred_width[T: SimdLane]() -> int
```

`simd.preferred_width.[T]()` returns the target's preferred SIMD lane count for
`T` as a compile-time constant in `1..=64` (for example, `16` for `u8`, `4`
for `f32`, and `2` for `f64` on 128-bit baseline vector targets). It works
in `const` declarations, in generic type arguments (`Simd[T, const simd.preferred_width.[T]()]`),
and at runtime.

`view [T]` and `view mut [T]` also provide proven-length SIMD chunk iteration when
`T: SimdLane` and `1 <= N <= 64`:

`xs.simd_chunks.[N]()` returns a pair: a built-in traversal of complete
`Simd[T, N]` groups and a view of the remaining elements. The shared form
lends read access and returns a `view [T]` tail. Exclusive traversal lends
writable groups and returns a disjoint `view mut [T]` tail. These groups
are storage projections, not a promise of a user-callable `next`.

For an unrestricted `const W: int`, guard `xs.simd_chunks.[W]()` with
`comptime if W >= 1 and W <= 64`. The checker uses that range only in
the true arm. `comptime if W == 4` also suffices. With `const W: Index[64]`,
`xs.simd_chunks.[const W + 1]()` needs no guard: adding one maps `0..=63`
to `1..=64`. The compiler checks the generic body once and
specializes only the selected arm.

The tail has `len() % N` elements. Splitting does not allocate or require
per-group bounds checks. Since `Simd[T, 1] == T`, one width-generic function
can process both groups and individual remaining elements:

```vero
import std.simd
import std.simd.Simd

const W = simd.preferred_width.[f32]()

fn scale[const N: int](x: Simd[f32, N], factor: f32) -> Simd[f32, N] {
    return (x < 0.0).select(x * 0.5, x) * factor
}

fn apply(mut xs: [f32], factor: f32) {
    var (chunks, tail) = xs.simd_chunks.[W]()
    for v in mut chunks {
        v = scale(v, factor)
    }
    for x in mut tail {
        x = scale(x, factor)
    }
}

fn main() {
    var xs: Array[f32, 5] = [-4.0, 2.0, 0.0, 4.0, -2.0]
    apply(mut xs, 2.0)
    assert(xs[0] == -4.0 and xs[1] == 4.0 and xs[4] == -2.0)
}
```

Use `Simd.[T, N].splat(value)` or `Simd.[T, N].load(src, base)` when the expected
vector type does not already supply `T` and `N`. For example, with
`v: Simd[u64, N]`, `v >> 64` traps, whereas `v.wrapping_shr(64)` returns `v`.

Widen before the operation that needs the larger range. For two byte
vectors, `(a.widen.[i32]() * b.widen.[i32]()).reduce_sum()` computes a dot
product in `i32`. Even 64 products of 255 by 255 fit. Widening the product
instead would still multiply in `u8` and could trap. The [widening rule](../spec/07-numerics-and-text.md#defined-numerics)
is identical for one byte and a block of bytes.

Value-only operations are `portable` on CPU and GPU. `replace` returns
a vector with the selected lane replaced. `reduce_sum` uses the scalar
addition and accumulation order specified in
[portable SIMD](../spec/07-numerics-and-text.md#portable-simd); integer
`reduce_wrapping_sum` sums lanes modulo `2^width`. Min and max return the
smallest and largest lane, respectively. Floating min and max propagate NaN
and order negative zero below positive zero. `load` and `store` check the
contiguous range `base..base + N` once. `load_or` checks `0 <= base <= src.len()`,
loads available lanes up to `src.len()`, and fills trailing lanes with `fill`
without reading past the end. `load_partial` returns the same lanes together
with `Mask.[N].prefix(src.len() - base)`. At the end of the span no lane is
active. At width one the result is `(T, bool)`. Use this form when the fill
could match a query or otherwise change a result.

Masked loads and stores on host spans operate
in host space: active lane `i` accesses element `base + i` with ordinary
checked indexing; inactive lanes evaluate no address, load the
corresponding fallback lane, and leave destination memory untouched on store.
The operations allocate no storage and carry no span loan beyond the call.

## `std.compute` and `std.gpu`

### Storage and views

`compute.Tensor[T]` currently owns a one-dimensional host sequence.
`compute.Tensor.from_span` copies the input elements in order. The tensor
retains no loan on the input, and construction performs no GPU upload.
A GPU block’s
`tabulate` returns a `Tile` that lends read-only access to workgroup
scratch, not a slice of a `Tensor`.

`Index[N]` is a checked integer in `0..N`.
`Index.[N].new(i: int) -> Index[N] ! NumericError` succeeds exactly
when `0 <= i < N` and fails when `N <= 0`, `i < 0`, or `i >= N`.
Expected types infer `N` through `?` or `.or_trap()`, as in
`v.extract(Index.new(i).or_trap())`.
Construction takes constant time and allocates no storage.
An index widens losslessly to `int` in integer arithmetic and ranges, or
explicitly via `i.widen.[int]()` / `i.widen.[i64]()`. An `R`-by-`C`
tile uses `Index[R]` for its row and `Index[C]` for its column.

`std.compute` exports `DeviceSpan[T]` and `DeviceMutSpan[T]` for
shared and exclusive contiguous device regions, respectively. Both
expose `len(self) -> int` on the host for describing launch or
transfer regions. Only executing device code can directly index
their elements. `DeviceMutSpan[T].span(self) -> DeviceSpan[T] from self`
lends the same range for shared access in constant time, excluding
overlapping writes for the lifetime of the resulting view.

`portable fn` supplies the common CPU and GPU ceiling. GPU kernels add
grid and workgroup operations. See
[memory spaces and transfer](../spec/08-concurrency-and-compute.md#memory-spaces-and-transfer).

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

fn accelerator() -> Target?
fn Tensor.from_span[T: Transfer + Copy](input: [T]) -> Tensor[T] ! Error
fn map_reduce[T: Transfer, U: Transfer](
    target: Target, input: Tensor[T], map: (T) -> U,
    reduce: (U, U) -> U, take seed: U, policy: ReducePolicy,
) -> U ! Error
fn map_to_host[T: Transfer, U: Transfer](
    target: Target, input: Tensor[T], map: (T) -> U,
) -> List[U] ! Error
```

Placement is strict. Refuse an unsupported target, operation or shape
before submission rather than substituting another backend. An execution
error after submission is not a refusal. Choose `.Cpu` explicitly. `compute.accelerator()` returns `None` or
`Some(.Gpu(selector))` with an opaque `GpuTarget`. Discovery
does not guarantee admission for a later operation. `.Tensor` and its
opaque `TensorTarget` selector are reserved for future placement; there
is no TPU discovery or execution yet.

`VERO_GPU_BACKEND` selects the runtime backend for `compute.accelerator()`
and `gpu.open()`. The default, `auto`, tries CUDA first on Linux, then
Vulkan if CUDA fails to open. On macOS with Apple silicon, `auto` tries
only Metal. To require one backend, set `cuda` (Linux), `metal` (macOS with
Apple silicon) or `vulkan` (either platform). An explicit choice never falls
back. Unknown values and unsupported choices make the GPU unavailable.

`map_to_host` and `map_reduce` borrow the host tensor and complete before
returning. GPU placement includes the transfers and does not silently fall
back to the CPU. `compute.Error` distinguishes `Allocation`, `Unavailable`
and `Execution`. Mapping and reduction callables must satisfy the portable
ceiling and the selected placement's capture and transfer rules. A portable
function or an eligible owned closure can supply a mapper. GPU captures
transfer as individual values.

Use `pure portable fn` for a named mapper or combiner shared by
`reduce` and `map_reduce`. The former requires purity and `Share`;
the latter requires portability even on `.Cpu`. For example:

```vero
pub pure portable fn add(a: u8, b: u8) -> u8 { return a.wrapping_add(b) }
```

`map_reduce` does not materialize the full mapped tensor. GPU reduction
uses scratch buffers for partial results and waits between passes.
`.FixedTree` preserves logical order within a fixed tree whose grouping
is independent of worker count. `.WrappingSum` requires fixed-width
integer addition modulo the accumulator width and permits regrouping of
that sum. The seed combines once with the reduced value, and empty
input returns the seed. `map_to_host` includes output allocation and
required transfers, returning a completed host owner in logical order.

### Parallel CPU operations

```vero
fn compute.fill[T: Send](
    mut out: [T],
    compute: (pure (int) -> T) + Share,
    chunk_size: int = 256,
) -> void
fn compute.for_each_chunk[T: Send](
    mut out: [T],
    chunk_size: int,
    visit: (pure (int, mut [T]) -> void) + Share,
) -> void
fn compute.reduce[T: Share, U: Send + Storable](
    input: [T],
    map: (pure (T) -> U) + Share,
    combine: (pure (U, U) -> U) + Share,
    take seed: U,
    chunk_size: int = 256,
) -> U
```

These operations run independent, deterministic work directly on borrowed host
spans using scoped worker tasks, falling back to serial execution if a task
spawn is refused. Every callback must be `pure` and `+ Share`, so it cannot
mutate captured state, park, block, or perform I/O. Each operation requires
`chunk_size > 0` and completes every element before returning normally.
The traversal cooperates between chunks even on serial fallback. Cancellation
doesn't skip work. A callback must itself finish for the traversal to progress.

- `fill` assigns `out[i] = compute(i)` for every `0 <= i < out.len()`.
- `for_each_chunk` partitions `out` into fixed logical chunks of length
  `chunk_size` (with a shorter final tail when `out.len()` is not a multiple)
  and invokes `visit(base, mut chunk)` for each chunk. Chunk boundaries depend
  only on `out.len()` and `chunk_size`, never on the active worker count.
  Because `pure` permits mutating explicit `mut` parameters and using
  [SIMD](#stdsimd), `visit` can vectorize directly over `mut chunk`.
- `reduce` maps each element and combines values using the same binary tree
  grouping as `ReducePolicy.FixedTree`, combining `seed` once on the left
  (or returning `seed` without calling `map` or `combine` when `input` is
  empty). Results match `map_reduce(..., .FixedTree)` across serial and
  parallel execution.

```vero,run
import std.compute

fn main() {
    var xs: Array[f32, 8] = [0.0f32; 8]
    compute.fill(mut xs[..], |i| (i + 1).round_to.[f32](), chunk_size: 4)
    compute.for_each_chunk(mut xs[..], 4, |_base, mut chunk| {
        for i in 0..chunk.len() {
            chunk[i] = chunk[i] * 2.0f32
        }
    })
    let total = compute.reduce(xs[..], |x| x, |a, b| a + b, 0.0f32, chunk_size: 4)
    assert(total == 72.0f32)
}
```

### Byte histogram

```vero
fn compute.histogram_u8(target: Target, input: [u8]) -> Array[u64, 256] ! Error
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

fn upload[T: Transfer + Copy](self, input: [T]) -> DeviceBuffer[T] ! Error
fn allocate_zeroed[T: Zeroable](self, n: int) -> DeviceBuffer[T] ! Error
fn allocate_filled[T: Transfer + Copy](self, n: int, value: T) -> DeviceBuffer[T] ! Error
fn span(self) -> DeviceSpan[T] from self
fn len(self) -> int
```

`gpu.open` opens the default supported device. `gpu.Error` reports
device discovery, allocation, admission, transfer, or execution failure.
A device buffer owns initialized elements. `upload` completes a copy
from a host span. `allocate_zeroed` uses the compiler-checked
[`Zeroable` marker](../spec/08-concurrency-and-compute.md#memory-spaces-and-transfer)
to initialize every element with its valid all-zero representation.
`allocate_filled` repeats a valid value by
its transferable representation. On a `DeviceBuffer[T]`, `buffer.span()` lends a shared
`DeviceSpan[T]` and `mut buffer.span()` lends an exclusive `DeviceMutSpan[T]`.
Both span types count lengths in elements. An exclusive span
cannot be duplicated. Device operations borrow the device handle for
reading and manage admission and allocation through it.

`Launch[R, C]` is a host descriptor for a kernel taking
`gpu.Grid[R, C]`. `linear(n)` requests `n` one-lane workgroups.
`tiled.[R, C]((gx, gy))` requests a grid of `gx` by `gy` workgroups,
each with `R` rows and `C` columns. Empty grids do no work and are
admissible only when the kernel's required coverage is satisfied.
The kernel descriptor records the grid shape in dimension order,
including symbolic extents before specialization. Shape agreement alone
does not prove coverage or disjointness. Admission checks counts, extent arithmetic, shape, device limits,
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
    mut dst: [T]) -> Completion[void] ! gpu.Error
Completion[R].wait(take self) -> R ! gpu.Error
```

`submit` and `download_async` borrow storage. A refusal releases the
prepared loans. After admission, the loans protect the spans until
completion or proven quiescence. `download_async` checks device association
and matching lengths before admission and copies initialized elements.

Consume the handle with `wait()` to observe the result and release those
loans, even on failure. An admitted job can leave completed writes in place;
typed destinations remain initialized and valid. Discarding the handle
does not release the loans early. Lexical retirement drains the work before releasing the destination,
including on early exits and cancellation. Dropping a ticket or moving it
through another value does not make the readback bytes available. A wait
must establish completion or quiescence before it gives back access.
The [transpose specimen](../../tests/specimens/gpu-transpose/main.vro) explicitly waits
after each kernel before reusing its buffers and again before reading the
host result.

On Vulkan and CUDA a failed wait does not copy staged data into the host
destination. The runtime retries synchronization, not the operation. These
rules apply to scope cleanup as well as explicit waits:

- Vulkan retries fence timeouts. Device loss ends the wait with an error.
  For other fence errors, the runtime waits for the queue to become idle
  or report device loss before releasing resources. Device loss during
  submission also requires this queue check and returns no handle. The
  queue check retries resource exhaustion and aborts on unexpected errors.
- The experimental CUDA backend retries a failed stream synchronization.
  If it cannot confirm that
  the stream has finished, it aborts the process rather than returning
  access to storage the GPU may still be using.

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
[direct GPU kernels](../spec/08-concurrency-and-compute.md#direct-gpu-kernels).
