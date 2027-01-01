# Prelude and core traits

[Standard library](README.md) · [Naming and API conventions](#naming-and-api-conventions) · [Core traits](#core-traits)

## Naming and API conventions

An operation that can fail normally returns a typed error. Use
`items.push(take item)?` to transfer ownership, or `push_recover` when
the caller needs the rejected owner back. Some APIs still pair trapping
and recoverable variants. Check the result type rather than inferring
failure behavior from the name.

Signatures here qualify methods with their receiver type for lookup.
For example, `fn Items.next(...)` denotes a method declared as
`fn next(...)` inside an `impl` block, not a dotted declaration in source.

Parameter names in ordinary signatures are also argument labels, including
on compiler intrinsics. Raw pointer methods take positional arguments only. For example, `int.parse(s: "3")`,
`1.wrapping_add(other: 2)` and `math.sqrt(x: 9.0)` use the same operations
as their positional forms. Arguments evaluate once in written order.

Borrowed results use `from` to name their backing input. A dependent view
can be projected and passed onward as long as that source is valid and
available for the required access. A mutable view grants exclusive
access. Obtaining another exclusive view of the same storage requires a
checked disjoint split or release of the first view.

`Option[T]` (also `T?`) has prelude constructors `Some(x)` and `None`.
`Result[T, E]` has prelude constructors `Ok(x)` and
`Err(e)` and is `@must_use`. Postfix `?` propagates absence or error
to the corresponding outer wrapper. See
[typed propagation](../spec/04-control-and-errors.md#result-first-error-handling).

### Prelude helpers

`fn assert(cond: bool) -> void` does nothing when `cond` is true and traps
when it is false in every build, including test builds.
`trap() -> never` stops at the call site without running cleanup. Use it
for a broken invariant, not to propagate an expected error.
Standard library error types implement `Debug`.
Payload-bearing errors such as `SendError[T]` require their payload
types to implement `Debug`.

### Option and Result

```vero
# Option[T]
fn is_some(self) -> bool
fn is_none(self) -> bool
fn or_trap(self) -> T
fn map[U](take self, f: (take T) -> U) -> Option[U]
fn and_then[U](take self, f: (take T) -> Option[U]) -> Option[U]
fn ok_or[E](take self, take err: E) -> Result[T, E]

# Result[T, E]
fn is_ok(self) -> bool
fn is_err(self) -> bool
fn or_trap(self) -> T
fn map[U](take self, f: (take T) -> U) -> Result[U, E]
fn map_err[F](take self, f: (take E) -> F) -> Result[T, F]
fn and_then[U](take self, f: (take T) -> Result[U, E]) -> Result[U, E]
```

The predicates borrow the receiver. `or_trap` is a compiler-lowered assertion
that extracts the `Some` or `Ok` payload (preserving move and view-dependency
rules) or traps at the call site on `None` or `Err`. `map` and `and_then` consume it and
pass the `Some` or `Ok` payload to `f`, leaving `None` or `Err` unchanged.
`map` wraps the new value; `and_then` returns the callback's result directly.
`map_err` transforms only `Err`. A [positional constructor](../spec/06-callables-and-erasure.md#callables-and-function-values)
such as `Failure.Input` can supply the callback. `ok_or` turns `Some(x)` into
`Ok(x)` and `None` into `Err(err)`. It takes `err` even on success.

### Mutable single-place view `Mut[T]`

`Mut[T]` is an affine, non-`Storable` exclusive view of one writable value,
the single-element counterpart to `view mut [T]`:

```vero
fn Mut.from(mut value: T) -> Mut[T] from value
accessor always access(mut self) -> mut T
accessor always inspect(self) -> read T
```

### Numeric methods

For `T` in `int`, `uint`, `i8`, `i16`, `i32`, `i64`, `u8`, `u16`, `u32`, `u64`
(and `widen`/`exact`/`round_to` also on `f32`, `f64`, and `Simd[T, N]`):

```vero
fn widen[D](self) -> D
fn exact[D](self) -> D ! NumericError
fn round_to[D](self) -> D
fn try_add(self, other: T) -> T ! NumericError
fn try_sub(self, other: T) -> T ! NumericError
fn try_mul(self, other: T) -> T ! NumericError
fn saturating_add(self, other: T) -> T
fn saturating_sub(self, other: T) -> T
fn saturating_mul(self, other: T) -> T
```

Use `x.widen.[i32]()` to require a [statically lossless widening](../spec/07-numerics-and-text.md#defined-numerics).
If an upstream change makes the source range too large, the call fails to
check. Use `x.exact.[i32]()` to handle an out-of-range or inexact conversion at
runtime (with `?`, `catch`, or `.or_trap()`), and `x.round_to.[f64]()` when IEEE
rounding is intended.

When the mathematical result falls outside the range of `T`, `try_`
returns a `NumericError` and `saturating_` clamps to the nearest endpoint.
For example, `0u8.saturating_sub(1)` returns `0u8`.

The same integer types provide wrapping arithmetic and bit operations:

```vero
fn wrapping_add(self, other: T) -> T
fn wrapping_sub(self, other: T) -> T
fn wrapping_mul(self, other: T) -> T
fn wrapping_shl(self, count: T) -> T
fn wrapping_shr(self, count: T) -> T
fn count_ones(self) -> T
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
is `-1`. The ordinary [checked operators](../spec/07-numerics-and-text.md#defined-numerics)
still trap on invalid counts.

`count_ones` counts set bits in the `W`-bit representation, including the
sign bit: `(-1i16).count_ones()` is `16i16`.
`leading_zeros` and `trailing_zeros` count consecutive zero bits from the
most and least significant end, respectively. Both return `W` for zero.
Rotations wrap bits around the opposite end, masking the count like the
wrapping shifts. `swap_bytes` reverses byte order, leaving 8-bit values
unchanged. These scalar operations are total, allocate nothing and are
available in portable functions.

## Core traits

`std.ops` exports the comparison traits, `Ordering`, and the fixed
[operator traits](../spec/05-generics-and-traits.md#fixed-operator-traits-and-scalar-const-fn).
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
    type Error: Storable
    fn try_clone(self) -> Self ! Self.Error
}

pub enum CloneError[E] {
    Storage(AllocationError),
    Item(E),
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
    fn write(mut self, bytes: [u8]) -> void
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

Use `Clone` when duplication cannot fail and `TryClone` when it can.
An explicit `TryClone` implementation determines the error type and must
leave the source valid on failure. Otherwise `try_clone()` copies a
`Copy` value or calls `clone()` on a `Clone` value. Both fallbacks
have `Error = never`, so `42.try_clone()` returns `Result[int, never]`.
Use `42.try_clone()?` to extract the integer even in a non-fallible function.
A generic `T: Clone` can still have an explicit `TryClone` implementation:
use `clone()` for the infallible operation.

`List[T]` and `Box[T]` implement `TryClone` for `T: TryClone + Storable`.
To copy a list of borrowed views, use `List.from(rows[..])?` instead.
The `try_clone()` error is
`std.ops.CloneError[T.Error]`. `Storage` means the new container could
not allocate. `Item` carries the payload error unchanged, even when it
is itself an allocation error. Nested owners preserve each layer. A
generic caller cloning any `T: TryClone` can declare `-> T ! T.Error`.

When the payload cannot fail, `Item(never)` is impossible. A caller that
only exposes allocation errors can handle `Storage` alone:

```vero
fn snapshot(rows: List[Text]) -> List[Text] ! AllocationError {
    return rows.try_clone() catch .Storage(e) => fail e
}
```

`Equal` is an equivalence relation, and `Order` is a total order
whose equal comparison agrees with `Equal`. Every `Order` type
implements `PartialOrder` by returning `Some(self.cmp(other))`.
`PartialOrder` returns `None` for unordered operands. Equal values
feed the same bytes to the hasher. `Debug` and `Display` borrow the
value and stream UTF-8 under the [text sink contract](text.md#presentation).

All built-in scalars (`bool`, integers including `int` and `uint`,
`f32`, and `f64`), `Str`, and `Text` implement `Debug` and
`Display`. `bool`, integers, `Str`, and `Text` implement
`Equal`, `Order`, and `Hash`. Booleans order false before true.
Text and string views order lexicographically by UTF-8 bytes and use
the same bytes for equality and hashing, without normalization.
`f32` and `f64` implement `PartialOrder`, with NaN unordered.

`Array[T, N]`, `List[T]`, `view [T]`, `view mut [T]`, `Map[K, V]`,
`Set[T]`, `Box[T]`, `Option[T]`, `Result[T, E]`, and tuples
implement `Debug` when their component types implement it. `never`
satisfies `Debug`, so an impossible variant does not prevent formatting.
Arrays, lists, spans, mutable spans, boxes, options, results, and
tuples implement `Equal`, `Order`, and `Hash` when their components
satisfy the corresponding traits. Sequences compare lexicographically,
boxes by payload, tuples by position, and wrappers by case then payload
(`None` before `Some`, `Ok` before `Err`). Maps and sets have
content equality independent of insertion order. Maps require equality
on values as well as the key bounds of the map, and sets use the
element equality required by the set.
