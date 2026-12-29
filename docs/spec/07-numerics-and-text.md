# 7. Numerics, Text, and I/O

## Defined numerics

`int` and `uint` have the target's native integer width and are distinct
from `i8`, `i16`, `i32`, `i64`, `u8`, `u16`, `u32`, and `u64`.
Lengths, capacities, indices, and index differences use `int`. Every
length satisfies `0 <= len <= int.max`, including for zero-sized elements.
Index arithmetic can produce negative intermediates. An invalid index traps
through `[]` and returns `None` through `get`.

Arithmetic has the same semantics in every build mode. Integer operations
are checked by default. Addition, subtraction, multiplication, signed
negation, and left shift trap if the exact result is out of range. Division
truncates toward zero and traps on zero or signed minimum divided by
minus one. Remainder has the dividend's sign, traps on zero, and yields
zero for signed minimum modulo minus one. For `<<` and `>>`, counts must be in
`0..width`. Signed right shift extends the sign bit.

For integer addition, subtraction and multiplication, `try_add`, `try_sub`
and `try_mul` return `T ! NumericError` instead of trapping on overflow.
The `wrapping_` variants reduce the result modulo `2^width`, where `width`
is the type width in bits. The `saturating_` variants clamp to the nearest
endpoint. See [numeric methods](../stdlib/core.md#numeric-methods) for
wrapping shift counts and `count_ones`.

`Index.[N].new(i: int) -> Index[N] ! NumericError` requires `0 <= i < N`
for success and returns `NumericError` otherwise. A nonpositive bound admits
no values. The expected type can supply the bound, including through `?` or
`.or_trap()`, as in `v.extract(Index.new(i).or_trap())`.
An `Index[N]` widens losslessly to `int` in integer arithmetic and ranges
(as in `by * side + r`), or explicitly via `r.widen.[int]()` / `r.widen.[i64]()`.
Two `Index` operands in ordinary integer arithmetic compute an `int`
result. Arithmetic still uses the usual checked `int` rules.
`Tile` indexing uses the original `Index[R]` and `Index[C]` types.

All other numeric value conversions use three shape-preserving methods
uniform across scalars (`Simd[T, 1] == T`) and `Simd[T, N]`, each taking an
explicit destination lane type `[D]`:

- `x.widen.[D]() -> Simd[D, N]` evaluates `x` once and preserves its value
  without a runtime check or rounding. `D` must be distinct from the source
  type and contain the entire source range on every supported target (both
  32-bit and 64-bit native `int`/`uint`):
  - integers: `{i8} -> {i16, i32, i64, int}`, `{i16} -> {i32, i64, int}`,
    `{i32} -> {i64, int}`, `{int} -> {i64}`, `{u8} -> {u16, u32, u64, uint, i16, i32, i64, int}`,
    `{u16} -> {u32, u64, uint, i32, i64, int}`, `{u32} -> {u64, uint, i64}`,
    `{uint} -> {u64}`;
  - integer to float: `{i8, u8, i16, u16} -> {f32, f64}`, `{i32, u32} -> f64`;
  - float to float: `f32 -> f64`.
  A generic definition must establish the rule without specialization;
  `T: SimdLane` alone is insufficient.
- `x.exact.[D]() -> Simd[D, N] ! NumericError` succeeds iff every lane converts
  with exact mathematical value (in range, finite, non-NaN, no fractional part,
  no rounding loss). Compose `trunc()`, `floor()`, `ceil()`, or `round()` before
  `exact.[D]()` for explicit float-to-integer rounding (e.g., `x.trunc().exact.[i32]()?`),
  and use `.or_trap()` when a failure violates an established invariant.
- `x.round_to.[D]() -> Simd[D, N]` converts any integer or float source to `f32`
  or `f64` using IEEE 754 round-to-nearest, ties-to-even; precision loss and
  overflow to infinity are permitted.

Wrapping and saturating arithmetic do not change conversion rules.
A literal takes its type from local constraints; unconstrained integer and
float literals default to `int` and `f64`.

Integer types provide `parse(s: Str, radix: int = 10) -> T ! ParseIntError`
for strict ASCII text parsing in bases `2..=36` without implicit whitespace trimming
or allocation (see [integer parsing](../stdlib/text.md#integer-parsing)).

`f32.parse(s)` and `f64.parse(s)` accept a complete ASCII decimal and
round directly to the destination precision. They return `ParseFloatError.Empty`
for empty input and `ParseFloatError.Invalid` for malformed input or a
result that would be infinite. Underflow to signed zero succeeds. Unlike
source literals, the [decimal parser](../stdlib/text.md#floating-point-parsing)
accepts `.5` and `1.` but not separators or type suffixes.

`f32` and `f64` follow strict IEEE 754 semantics with round-to-nearest,
ties-to-even at each operation. Signed zero, subnormals, infinities, and
NaNs are preserved according to the operation. Arithmetic NaN payloads
are unspecified. `to_bits` and `from_bits` preserve exact bits.
`mul_add` explicitly requests a fused operation. Other fusion,
reassociation, and numerical relaxation require an explicit policy.
See [operational ceilings](08-concurrency-and-compute.md#operational-ceilings).

### Ranges

Ranges `a..b`, `a..=b`, and `a..` exclude the upper endpoint, include
it, or leave it open, respectively. An omitted start is zero: `..b`,
`..=b`, and `..` mean `0..b`, `0..=b`, and `0..`. This applies to
range values, loops, and slices. In range construction, `Index[N]`
endpoints widen to `int`; the other endpoint must be `int`, widen from
`Index`, or infer as `int` from a literal. Bounded integer ranges ascend,
are empty when inverted, and stop after their last element without
overflow. An open range checks each successor for overflow, but never
computes a successor after traversal stops. Slicing with an open upper
endpoint uses the source length.

## Portable SIMD

`std.simd.SimdLane` is sealed and implemented by `int`, `uint`, `i8`, `i16`,
`i32`, `i64`, `u8`, `u16`, `u32`, `u64`, `f32`, and `f64`.
Writing `std.simd.Simd[T, N]` in a generic signature imposes
`T: SimdLane` and `1 <= N <= 64` for compile-time `N`. These
constraints are checked at call sites and available inside the generic
body. `Mask[N]` holds one boolean per lane and imposes the same width
constraint. For `N == 1`, `Simd[T, 1]` normalizes canonically to `T` and
`Mask[1]` normalizes canonically to `bool`, so a width-generic function over
`Simd[T, N]` applies directly to scalars without wrapper conversions.
This also holds for a generic `T: SimdLane`: a scalar argument of type
`T` fixes an inferred width to one. An implementation for every width
over a particular lane type overlaps an implementation for that scalar.
Lane zero is stored first in `Simd`. For a
scalar byte width `W`, lane `i` starts at byte `i * W`, the vector
has size `N * W` and alignment `W`, and its representation has no
padding. All bytes are initialized, so vectors satisfy `Transfer`
and `Zeroable`.

Arithmetic applies the scalar rules independently to each lane.
Binary operators, compound assignments, integer methods (`wrapping_*`), and
`Mask.select` accept a scalar of the **exact same lane type `T`** alongside
`Simd[T, N]` (broadcasting it to every lane), including unconstrained numeric
literals inferred to `T` such as `v * 2.0`, `v >> 1`, or `v.wrapping_shl(1)`.
Mixed scalar widths remain rejected, and ordinary function arguments do not
implicitly broadcast scalars to multi-lane vectors.
Checked arithmetic traps if any lane violates its scalar precondition.
Floats use strict IEEE semantics, with the same explicit relaxation
policy as scalars. Portable kernels use total operations such as
`wrapping_add` or prove that every active lane meets the preconditions
of an operation that could trap.

Lane comparisons (`==`, `!=`, `<`, `<=`, `>`, `>=`) apply the scalar
comparison to each lane and return `Mask[N]` (which is `bool` when `N == 1`).
`&`, `|`, `^`, and `~` combine or invert masks lane by lane (including eager
bitwise operators on `bool`); `and` and `or` remain short-circuiting
`bool`-only control flow. `any()` and `all()` test the lanes, `count()` counts
true lanes, `first()` returns the lowest true `Index[N]` if any, and
`to_bits()` maps lane zero to the least significant bit. `mask.select(a, b)`
evaluates both arguments in ordinary call order, then chooses independently
in each lane. It does not suppress a trap in either argument. Horizontal
`reduce_sum` starts with lane zero and adds successive lanes. Under strict FP,
the result is exactly `((v[0] + v[1]) + v[2]) + ...`, rounded at each addition.
Integer `reduce_wrapping_sum` sums lanes modulo `2^width` and permits
associative regrouping. A one-lane reduction returns that lane. An explicit
fast-math policy that permits reassociation can change floating-point grouping.

`Simd.load` and `Simd.store` access `N` contiguous elements with a checked
range. `Simd.load_or` checks `0 <= base <= src.len()`, loads available lanes
up to `src.len()`, and fills trailing lanes with the supplied scalar without
reading past the end. `Simd.load_partial` has the same checks and returns
both that value and a mask with lane `i` true exactly when
`i < src.len() - base`. This mask depends only on the range, not the fill.
Masked loads and stores perform no address calculation
or memory access for masked-off lanes; active lanes retain ordinary bounds
and access checks. Scalar lowering is permitted. Native register width
and C ABI compatibility are outside this representation contract.
See [standard SIMD APIs](../stdlib/compute.md#stdsimd).

## Bytes and validated UTF-8 text

`Text` owns immutable UTF-8. `.clone()` retains the backing
storage in O(1). [Compaction and byte conversion](../stdlib/text.md#stdtext)
can copy. Compaction changes a handle only on success. Conversion consumes
it; `into_bytes_recover` returns it on refusal.

`Str` is a
zero-copy, `Copy` UTF-8 view whose validity follows its source. Text
literals are `Str` backed by program-long storage. `Text` and `TextBuilder`
lend a `Str` with `.str()` or through the
[read coercion](02-ownership-and-borrowing.md#read-text-views). `Text`
forwards the [slicing and other view operations](../stdlib/text.md#stdtext)
to `Str` without copying, preserving the backing loan.

`Bytes` is `List[u8]`. `view [u8]` and `view mut [u8]` give shared and
exclusive byte access. Validating a shared byte span yields a `Str`
view into the same storage on success. `.bytes()` on `Str` or `Text`
is O(1) and preserves that dependency. `Str.len()` returns the byte length as an
`int` and `Str.is_empty()` tests for zero bytes. Both take constant
time. Counting scalars requires a scan.

### Slicing

On an array, list, or span, `xs[i]` selects an element for an integer
index. A `Range[int]` selects a view: `xs[a..b]` lends a shared `view [T]`,
even if `xs` is a `view mut [T]`. `mut xs[a..b]` lends a `view mut [T]`
from a writable array, list or exclusive span. A shared span cannot grant
exclusive access. Neither `var` nor a parameter type makes a shared range
exclusive. The receiver is acquired once before evaluating the bounds
from left to right. Omitted starts mean zero; `xs[..]` spans all elements.
A named range works the same way as a range literal.

For recoverable bounds errors, `xs.try_slice(r)` returns
`view [T] ! SliceError` and `mut xs.try_slice(r)` returns
`view mut [T] ! SliceError`. In `mut xs.try_slice(r)?` the exclusive
projection is selected before propagating a failure.

`Str.slice(range) -> Str from self` and
`Str.try_slice(range) -> Str ! SliceError from self` use byte offsets.
Arrays, lists and spans use element offsets. All take `Range[int]`.
`a..b` has exclusive end `b`, `a..` ends at `len`, and `a..=b` includes `b`.
The normalized bounds must satisfy `0 <= start <= end <= len`. For an
inclusive range, first require `0 <= a <= b < len`, then use `b + 1` as
the exclusive end. This rejects reversed inclusive bounds without overflow.
Empty half-open ranges are valid. For `Str`, both normalized endpoints
must be UTF-8 scalar boundaries, including for an empty slice. Offset
`len` is a boundary. Invalid ranges trap in brackets or `slice` and return `SliceError`
in `try_slice`. A successful slice keeps its source dependency and takes
constant time without allocating or copying.

`TextBuilder` owns a growable UTF-8 buffer. `append` adds a complete
fragment or reports refusal without modifying the buffer. Finishing
transfers the buffer to `Text` without allocating.

### Named formats

A format literal captures values without allocating a string:

```vero
fn main() {
    var city = text("Lima")?
    var left = 2
    let line = f"{city}: {left} left"
    left = 1
    print(line)?
    let saved = text(f"{city}: {left} left")?
    city = text("Rome")?
    print(saved)?
}
```

The two lines show 2 and 1 respectively, both for Lima. A format value is
a `Copy` view with an inferred layout. Field expressions run once from
left to right. It borrows `Text` and `TextBuilder` as `Str` and copies
other `Copy + Display` fields, preserving their backing dependencies.
Moving the city assignment before the first write would invalidate
`line`. No string buffer is allocated for the capture. Each use renders
the fields again, so a custom `Display` can run more than once.

The prelude function `text` renders a `Display` value into independent
storage, returning `AllocationError` on refusal. It does not retain any
field loans. Use a generic `T: Display` parameter to pass a named format
to another module without taking a snapshot.

A `Text` annotation or a `Str` parameter does not trigger rendering.
Use `text(f"...")?` to make a snapshot, or pass the format directly
to `print` to stream it. See [standard text APIs](../stdlib/text.md#stdtext).

## I/O and formatting

`Write` accepts byte requests. `Output` extends it with explicit
`flush`. `ProgressWrite` additionally supports exact accounting when
the caller needs to resume after partial acceptance. Acceptance, flush,
and durability are distinct operations. See
[exact write progress](../stdlib/io.md#exact-write-progress).

`Display` renders validated UTF-8 to a `TextSink`. The prelude operation
`print` returns `void ! IoError` for stdout. With `to: mut out`, it calls
`TextSink.write_str` if the static type or declared bounds provide it,
otherwise `Write.write_all` with UTF-8 bytes. The result is `void` with
the selected trait's error type. Specialization cannot change this choice.
The first error
stops rendering and preserves earlier accepted output. See
[printing](../stdlib/text.md#printing).

[`std.fmt`](../stdlib/text.md#stdfmt) adapters implement `Display`. After
`import std.fmt`, `print(fmt.align(fmt.radix(255u8, 16), 4, .Right))?` streams
two spaces followed by `ff` and a newline. The adapter does not build an
intermediate `Text`.

A format literal passed directly to [a print operation](../stdlib/text.md#printing)
supplies its literal fragments and fields to the writer without building
an intermediate `Text`. Separators go between arguments, never between
fields of a single literal. As with separate arguments, field expressions
evaluate once, left to right, before the first write. Borrows last through
the call. A write error stops rendering, not argument evaluation. Unlike a stored
format, a direct field can borrow a non-`Copy` display value.

## Command diagnostics

An [untyped entry point](04-control-and-errors.md#errors-in-an-untyped-entry-point)
reports a failed `?` directly to stderr. It renders enum cases and
payloads, tuples, options, results and records with all fields public.
The leaves are unit, Booleans, integers, `NumericError`, `SliceError`
and text. Both `Str` and `Text` render as `<text>`, never their bytes.
A private field or unsupported payload requires explicit handling or
conversion. Reporting does not invoke custom `Debug` code.

The prelude marker `Diagnostic` describes exactly these shapes. It cannot
be implemented explicitly. A generic helper that reports an error needs
`E: Diagnostic`; a helper that only propagates it does not. Reporting
borrows the error, so it needs neither `Copy` nor `Storable`.

Each diagnostic is bounded to 1,024 bytes including a final LF. A failed
diagnostic write does not trigger another report or change the failure
status.

With an explicit result, hosted `main` can return `void`, `i64`, `void ! E`, or `i64 ! E`.
The fallible forms require `E: Debug`.
[`report`](../stdlib/system.md#stdprocess) marks the process unsuccessful without
leaving the current scope. It changes a final zero status to 1, even if
the diagnostic write failed. Otherwise successful `void` exits with status zero. Successful `i64` supplies the
status, subject to the host's exit-status representation. On `Err(e)`,
the hosted runner formats `e` via `Debug` to stderr and exits nonzero.
The entry point runs normal exit cleanup. There is no implicit exit flush.
