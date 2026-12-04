# 7. Numerics, Text, and I/O

Examples in this chapter use V2 specification syntax.

## Defined numerics

Vero separates target-sized integers (`int`, `uint`) from fixed-width integers (`i8`/`i16`/`i32`/`i64`, `u8`/`u16`/`u32`/`u64`) and IEEE-754 floats (`f32`, `f64`). Native types are distinct from fixed-width types even when widths match. There are no implicit numeric conversions or mixed-type arithmetic.

Lengths, capacities, offsets, array bounds, and index differences use signed
`int`. Logical counts and addressable object extents cannot exceed `int.max`,
including counts of zero-sized elements. Negative intermediates are valid
integers. Invalid indices return `None` through `get` and trap through `[]`.

Unconstrained integer and float literals default to `int` and `f64` after
local constraints resolve. Suffixes such as `0u64` and `1f32` fix types
immediately. Scalar byte literals such as `b'A'` and `b'\xe9'` have type `u8`.

| Integer operation | Contract in every build mode |
|---|---|
| `+`, `-`, `*`, signed `-x` | Exact result or overflow trap |
| `/` | Truncates toward zero. Division by zero and signed `MIN / -1` trap. |
| `%` | Remainder follows the dividend's sign. Division by zero traps. `MIN % -1 == 0`. |
| `&`, `\|`, `^`, `~` | Fixed-width two's-complement bit operations |
| `<<`, `>>` | Counts outside `0 <= count < width` trap. Signed right shift sign-extends. |

Integer primitives offer `try_add/sub/mul/div/rem/neg/shl/shr` as applicable,
returning `Result[Self, NumericError]`. They also offer explicit
`wrapping_*`, `saturating_*`, and rotations `rotate_left/right`.
`std.ops.CheckedAdd` expresses checked addition for generic numeric code.

Conversions are explicit. Integer destinations provide trapping `I.from`,
recoverable `I.try_from`, `I.wrapping_from`, and `I.saturating_from`.
`F.round_from` rounds to nearest even. `F.try_from` requires exact
representation and reports `.OutOfRange` or `.Inexact`.
Use `I.from_trunc` or `I.try_from_trunc` to truncate a float toward zero
before checking range. `from_bits` and `to_bits` reinterpret the exact bits.

Strict IEEE floating point rounds to nearest with ties to even in the
result format, preserving signed zero and gradual underflow with IEEE
infinities and NaNs. NaN payloads are unspecified for arithmetic. Use
`mul_add` for explicit FMA. Reassociation, implicit FMA, and other
relaxations require an explicit policy under [Chapter 8](08-concurrency-and-compute.md#operational-ceilings).

`a..b`, `a..=b`, and `a..` are ascending iterable integer ranges.
Inverted ranges are empty. Use `slice(start, end)` or `try_slice(start, end)`
for a container sub-view.

## Bytes and validated UTF-8 text

`"é"` is a `TextView['static]` of validated UTF-8. `b"é"` is a
`ByteView['static]` of raw bytes. Both literals borrow static storage
and allocate nothing. There is no implicit conversion from bytes to text.

- `Bytes` owns raw bytes. `ByteView['a]` is a shared byte view with the
  validity of its backing storage.
- `TextView['a]` is a `Copy` view of validated UTF-8. Validation borrows
  the bytes for the same origin. `.len()` counts bytes in O(1).
  `.count_scalars()` scans Unicode scalar values. Slicing uses
  end-exclusive byte offsets and checks both bounds and scalar boundaries.
  `.as_bytes()` preserves the view's origin and requires no scan.
- `Text` is an affine owner of immutable, validated UTF-8. Borrowing a
  view is constant-time. Explicit sharing keeps the backing alive without
  copying bytes. Constructing from an arbitrary view can allocate.
- `TextBuilder` is an affine buffer that preserves valid UTF-8 during
  mutation. Freeze produces immutable `Text`. Recoverable conversions
  that take an owner return that actual owner when they refuse.

`f"count={count}, sum={sum}"` returns owned `Text`. It evaluates and
renders each field through `Display` before starting the next field.
Its hosted builder terminates at the first allocation refusal. The
[library text contract](../stdlib.md#stdtext) specifies recoverable
building, copying, and presentation adapters such as `fmt.hex`.

## I/O and formatting

### Exact write progress

`Write` accepts byte requests. `Output: Write` adds explicit `flush`.
`ProgressWrite` separately reports the exact accepted prefix on either
outcome. Acceptance cannot establish flush or durability. A fresh
request loan ends with the call. Results may retain independent loans
allowed by their declared types. See [exact progress](../stdlib.md#exact-write-progress)
and [external completion](04-control-and-errors.md#explicit-external-completion).

### Text presentation and exact output

`Display` borrows its value and streams validated UTF-8 fragments to
a `TextSink`, returning the first sink error unchanged. `print_to` uses
the supplied writer through `Write`. `print` selects stdout. Both
prepare call arguments in written order, render values from left to
right, stop at the first refusal, and leave earlier accepted output in
place. Neither adds implicit flush or a retry position. The
[library printing contract](../stdlib.md#printing) defines separators,
terminators, presentation, and fatal printing.

Hosted `main` returns `void`, `i64`, `Result[void, E]`, or
`Result[i64, E]`. It follows normal exit cleanup. A returned `Err`
causes an allocation-free report of the error type or variant to stderr
and nonzero exit. Returning from `main` performs no implicit drain,
flush, or retry of output on either outcome.
