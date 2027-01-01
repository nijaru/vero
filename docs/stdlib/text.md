# Text and formatting

[Standard library](README.md) · [`std.text`](#stdtext) · [`std.fmt`](#stdfmt)

## `std.text`

`Text` owns immutable UTF-8 and provides `str() -> Str from self`.
`Str` is a `Copy` view. `bytes() -> view [u8] from self` is constant-time
on `Str` and `Text`. `Text` and `TextBuilder` also lend a `Str`
[automatically in read contexts](../spec/02-ownership-and-borrowing.md#read-text-views). `Str.try_from_bytes(bytes) -> Str ! Utf8Error from bytes`
validates without copying.

On both `Str` and `Text`, `len() -> int` counts UTF-8 bytes and
`is_empty() -> bool` tests for zero bytes. `Str.get(i) -> u8?` returns
the byte at index `i`, even inside a multibyte scalar, or `None` if
`i < 0` or `i >= len()`. All three operations take constant time.

`Text` and `Str` follow the [core trait contracts](core.md#core-traits).

### Slicing

`Str.slice(range) -> Str from self` and
`Str.try_slice(range) -> Str ! SliceError from self` use byte offsets.
`Text` forwards both methods to its `Str` view without copying.
For `Str`, `view [T]`, and `view mut [T]`, `a..b` excludes `b`, `a..` ends at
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
fn trim(self, start: bool = true, end: bool = true, ascii: bool = false) -> Str from self
fn find(self, needle: Str, reverse: bool = false) -> int?
fn is_char_boundary(self, index: int) -> bool
fn starts_with(self, prefix: Str) -> bool
fn ends_with(self, suffix: Str) -> bool
fn contains(self, needle: Str) -> bool
fn strip_prefix(self, prefix: Str) -> Option[Str] from self
fn strip_suffix(self, suffix: Str) -> Option[Str] from self
fn split_once(self, sep: Str, reverse: bool = false) -> (Str, Str)? from self
fn lines(self, crlf: bool = false) -> opaque Cursor[Str] from self
fn split(self, sep: Str? = None) -> opaque Cursor[Str] from self, sep
```

`find` returns the byte offset of the first match, or the last match with
`reverse: true`, or `None`. An empty needle matches at `0` (or `len()` with
`reverse: true`). `is_char_boundary` tests whether an index is a valid UTF-8
scalar boundary, including `0` and `len()`. Out-of-range indices return `false`.

`trim` strips leading (`start: true`) and trailing (`end: true`) Unicode
`White_Space` scalars, or ASCII whitespace (`' '`, `'\t'`, `'\n'`, `'\r'`,
`'\x0c'`) when `ascii: true`.

`strip_prefix` and `strip_suffix` return the remaining slice on a match and
`None` otherwise. `split_once` returns the `(before, after)` views around the
first occurrence of `sep` (or the last with `reverse: true`), returning
`Some(("", self))` (or `Some((self, ""))` with `reverse: true`) for an empty
`sep`, or `None` if absent; both returned views keep `from self` and can
outlive a helper call. `contains` and `split_once` take worst-case linear time
in the combined byte lengths of the input and search string, including when
they share long repeated prefixes.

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
the number of input bytes. Both `lines` and `split` follow the [scoped iteration rules](../spec/05-generics-and-traits.md#scoped-iteration).

`view [u8]` provides matching byte-oriented views without UTF-8 validation:

```vero
fn find(self, needle: [u8], reverse: bool = false) -> int?
fn count(self, target: u8) -> int
fn starts_with(self, prefix: [u8]) -> bool
fn ends_with(self, suffix: [u8]) -> bool
fn strip_prefix(self, prefix: [u8]) -> Option[view [u8]] from self
fn strip_suffix(self, suffix: [u8]) -> Option[view [u8]] from self
fn lines(self, crlf: bool = false) -> opaque Cursor[view [u8]] from self
fn split(self, sep: u8) -> opaque Cursor[view [u8]] from self
fn split_once(self, sep: u8, reverse: bool = false) -> (view [u8], view [u8])? from self
```

`count` counts occurrences of one byte in a linear scan without
allocating. It returns zero for an empty span and treats NUL like any other
byte. For example, `data.count(b'\n')` counts LF delimiters, not an
unterminated final line.

`view [u8].find`, `starts_with`, `ends_with`, `strip_prefix`, and
`strip_suffix` mirror the `Str` operations on raw byte spans in linear time
without UTF-8 validation. `view [u8].lines` applies the same `b'\n'` / `b'\r'` rules as `Str.lines`.
`view [u8].split` visits `k + 1` byte spans around `sep`, and
`view [u8].split_once` returns `(before, after)` around the first `sep`
(or last with `reverse: true`) with `from self`. Because `Bytes` is `List[u8]`, callers can invoke these
through `bytes[..]` or at a `[u8]` parameter without copying.

To keep lines across calls, advance a mutable view instead of borrowing
a scoped visit. These methods are on the views, not their owners:

```vero
# Str
fn next_char(mut self) -> u32?
fn next_line(mut self, crlf: bool = false) -> Str? from value self
# view [u8]
fn next_line(mut self, crlf: bool = false) -> view [u8]? from value self
```

With `var rest = text.str()` or `var rest = bytes[..]`, each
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

`text.join(parts: [Str], sep: Str) -> Text ! AllocationError` copies the parts into one
owned result, inserting `sep` between adjacent parts, even empty ones. An
empty span gives empty text. It measures the byte count first and reserves
the output once. Work is linear in the part count plus output bytes.
Size overflow and allocation refusal return `AllocationError.Refused`.

### Integer parsing

```vero
@derive(Copy, Clone, Equal, Debug)
pub enum ParseIntError { Empty, InvalidDigit, Overflow }

pure fn T.parse(s: Str, radix: int = 10) -> T ! ParseIntError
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
outside `[T.min, T.max]` returns `Err(.Overflow)`; `T.min` parses
exactly for signed types without overflowing intermediate magnitude.
These methods are pure, non-suspending, O(`s.len()`), and allocate nothing.

### Floating-point parsing

```vero
@derive(Copy, Clone, Equal, Debug)
pub enum ParseFloatError { Empty, Invalid }

pure fn f32.parse(s: Str) -> f32 ! ParseFloatError
pure fn f64.parse(s: Str) -> f64 ! ParseFloatError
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
reject bytes outside ASCII. Whitespace uses the same set as
`trim(ascii: true)`.
`to_ascii_lowercase` and `to_ascii_uppercase` return `u8`, changing only
ASCII letters in the opposite case. All six operations take constant time
and allocate nothing.

Use `text(number)?` for the ordinary decimal spelling of an integer or
float, or `number.display(mut sink)?` to stream it without creating an
owner. For a specific base, integers provide
`to_text(self, radix: int) -> Text ! AllocationError`. For example,
`255.to_text(radix: 16)?` produces `ff`. Formatting uses lowercase
digits, a minus sign for negative values and no prefix or padding.
It handles the full integer range in time proportional to the digit
count. A radix outside `2..=36` traps.

### Integer byte encoding

`to_le_bytes()` and `to_be_bytes()` return the integer's bits in little-
or big-endian order, independent of the host byte order. The result is
an owned `Array[u8, N]` where `N` is the integer width in bytes. Signed
values use two's complement. Each call evaluates its receiver once,
takes constant time and allocates no heap storage. For wire formats use
a fixed-width type rather than the target-sized `int` or `uint`.

```vero
var packet = Bytes.new()
packet.extend(258u16.to_be_bytes())?
assert(packet[..] == b"\x01\x02")
```

### Endian byte reads

`view [u8]` and `view mut [u8]` provide two generic fallible byte-order reads
taking `offset: int` in bytes:

```vero
fn read_le[T](self, offset: int) -> T ! SliceError
fn read_be[T](self, offset: int) -> T ! SliceError
```

`T` may be any fixed-width multi-byte numeric type: `i16`, `i32`, `i64`,
`u16`, `u32`, `u64`, `f32`, or `f64`. A read of width `W` bytes requires
`0 <= offset <= self.len() - W`, checked before accessing any bytes, and
returns `SliceError` when out of bounds. Compose `.or_trap()` when the bounds
were already verified. The methods decode little-endian (`le`) or big-endian
(`be`) independently of host byte order, support unaligned offsets, take
constant time, allocate nothing, and return an independent scalar.

The prelude function `text[T: Display](value: T) -> Text ! AllocationError`
renders once into an independent owner, with no separator or newline.
For a `Str` this copies the bytes. For a named format or
`text(f"{city}: {left} left")?` it renders the captured fields directly
into the result builder. Refusal drops the partial output and leaves the
input with its caller. A custom display can still perform its own effects.
`Text.clone()` retains the same immutable backing storage in O(1).
Converting an arbitrary `Str` to owned `Text` may allocate and copy.
A text substring can retain a larger backing allocation.

```vero
fn compact(mut self) -> void ! AllocationError
fn into_bytes(take self) -> Bytes ! AllocationError
fn into_bytes_recover(take self) -> Bytes ! (AllocationError, Text)
```

`message.compact()?` replaces excess capacity with compact storage without
changing the bytes. Refusal leaves the original handle intact. Clones
keep their own reference to the original storage.

`(take message).into_bytes()?` reuses unique storage. If another owner
shares it, conversion copies the bytes. On refusal `into_bytes` drops
the consumed handle; `into_bytes_recover` returns it with the error.
Neither operation changes the bytes seen by other owners.

Both `Str` and `Text` provide these operations returning owned text:

```vero
fn to_ascii_lowercase(self) -> Text ! AllocationError
fn to_ascii_uppercase(self) -> Text ! AllocationError
fn replace(self, from: Str, to: Str) -> Text ! AllocationError
```

Case conversion changes only ASCII letters. `replace` substitutes `to`
for non-overlapping matches of `from` from left to right. An empty `from`
inserts `to` at every UTF-8 scalar boundary, including both ends.

`TextBuilder` owns a growable UTF-8 buffer.

```vero
fn new() -> TextBuilder
fn with_capacity(capacity: int) -> TextBuilder ! AllocationError
fn len(self) -> int
fn is_empty(self) -> bool
fn capacity(self) -> int
fn reserve(mut self, additional: int) -> void ! AllocationError
fn clear(mut self) -> void
fn append(mut self, text: Str) -> void ! AllocationError
fn str(self) -> Str from self
fn finish(take self) -> Text

impl TextSink for TextBuilder {
    type Error = AllocationError
    fn write_str(mut self, text: Str) -> void ! AllocationError
}
```

`new()` starts empty without allocating. `len` and `capacity` count bytes.
`clear` resets the length to zero without releasing capacity.
`with_capacity(n)` makes room for at least `n` bytes; `reserve` makes room for `additional`
bytes beyond the current length. Negative counts trap. On overflow or
allocation refusal, both return `AllocationError.Refused` without changing an
existing builder.

`append` copies the supplied text into the builder without consuming the
source. Both `append` and `write_str` report `AllocationError.Refused`
without changing the builder if the fragment does not fit and growth fails.
A fallible formatting operation can leave earlier fragments in place.
`str` borrows the current contents. `finish` transfers the buffer in
O(1) without allocating.

`text.build(f: (mut TextBuilder) -> Result[void, AllocationError]) -> Text ! AllocationError`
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
as it streams fragments in order. The [standard formatting adapters](#stdfmt)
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
    var out = stdout()
    balance(mut out, 775)?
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
Use `text.build(|mut b| print(value, to: mut b))` to keep an owned
line and handle allocation failure. Even an empty print returns a checked
result.

Values implement `Display`. The named options `sep:` and `end:` default
to a space and LF. An empty pack writes just the terminator. Arguments,
including the exclusive destination loan, are prepared in written order.
Values render left to right. The first sink failure stops rendering and
preserves earlier accepted output. See [standard streams](io.md#standard-streams)
for broken pipes and buffering.

A format literal is one argument. `print(f"total: {count}")?` writes
the same line as `print("total:", count)?`. Use
`print(f"total: {count}", to: mut out)?` for a supplied writer and
`end: ""` to omit the newline. Direct literals [stream their fields](../spec/07-numerics-and-text.md#io-and-formatting)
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
