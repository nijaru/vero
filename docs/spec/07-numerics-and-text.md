# 7. Numerics, Text, and I/O

## Defined numerics

Vero separates target-sized integers (`int`, `uint`) from fixed-width integers (`i8`/`i16`/`i32`/`i64`, `u8`/`u16`/`u32`/`u64`) and IEEE-754 floats (`f32`, `f64`). Native types are distinct from fixed-width types even when widths match. There are no implicit numeric conversions or mixed-type arithmetic.

- **Signed `int` for sizes and indices:** Collection lengths, capacities, offsets, and array bounds use signed `int` (`0 <= len <= int.max`, including logical counts of zero-sized elements). Negative intermediates like `len - 1` never wrap; invalid indices still fail (`get` returns `None`, `[]` traps).
- **Literal defaults:** Unconstrained integer/float literals default to `int`/`f64` only after local constraints resolve. Suffixes (`0u64`, `1f32`) fix type immediately. Scalar byte literals (`b'A'`, `b'\n'`, `b'\xe9'`) always have type `u8`.
- **Build-mode-independent arithmetic:**

| Operation | Contract (identical in debug and release) |
|---|---|
| `+`, `-`, `*`, signed `-x` | Exact result or defined overflow trap |
| `/` | Truncates toward zero; `/ 0` and signed `MIN / -1` trap |
| `%` | Dividend-signed remainder; `% 0` traps; `MIN % -1 == 0` |
| `&`, `\|`, `^`, `~` | Fixed-width two's-complement bit operations |
| `<<`, `>>` | Checked shift count (`0 <= count < width`, else trap); signed `>>` sign-extends |

- **Explicit alternatives:** Every integer primitive offers `try_add/sub/mul/div/rem/neg/shl/shr` returning `Result[Self, NumericError]`, plus `wrapping_*`, `saturating_*`, and `rotate_left/right`. `std.ops.CheckedAdd` abstracts checked addition across primitive and affine user numeric types.
- **Explicit conversions:**
  - `I.from(x)` (trapping), `I.try_from(x)` (`Result[I, NumericError]`), `I.wrapping_from(x)`, `I.saturating_from(x)`
  - `F.round_from(x)` (nearest-even), `F.try_from(x)` (exactness: `OutOfRange` or `Inexact`), `I.from_trunc(f)` / `I.try_from_trunc(f)`
  - `f32.from_bits`/`to_bits`, `f64.from_bits`/`to_bits`
- **Strict IEEE floating point:** Preserves signed zero, infinities, NaN, and gradual underflow. No implicit FMA fusion, reassociation, or fast-math flags; use `F.mul_add(b, c)` or explicit relaxed compute policies ([chapter 8](08-concurrency-and-compute.md)).
- **Ranges:** `a..b`, `a..=b`, and `a..` are iterable integer range values (ascending; inverted ranges are empty). Ranges do not index or slice containers—use explicit `slice(start, end)` / `try_slice(start, end)`.

## Bytes and validated UTF-8 text

Bytes are never silently treated as text, and byte offsets are never character indices.

- **Literals:** `"é"` is static `TextView[origin static]` (valid UTF-8); `b"é"` is static `ByteView[origin static]` (arbitrary bytes). Neither allocates.
- **`TextView[origin a]`:** `Copy` borrowed slice of valid UTF-8. `.validate(ByteView) -> Result[TextView, Utf8Error]`, `.len()` (byte count), `.count_scalars()` (O(n) scan), `.as_bytes()` (O(1)), `.slice(s, e)` / `.try_slice(s, e)` (checks bounds and UTF-8 scalar boundaries).
- **`Text`:** Affine owner of immutable validated UTF-8.
  - `Text.new()` (empty, zero alloc), `Text.from_static(TextView[origin static])` (zero alloc).
  - `Text.from_view(v) -> Text` (hosted copy, abort-on-OOM) and `Text.try_from_view(v) -> Result[Text, AllocationError]`.
  - `Text.from_bytes(bytes) -> Result[Text, TextError]` validates UTF-8 and freezes, returning the **actual `bytes`** on UTF-8 or allocation refusal.
  - `Text.share(self: ref Self) -> Self` and `Text.clone(self: ref Self) -> Self` share backing in O(1) without copying bytes (no refcount traffic on empty/static backing). `Text.compact()` / `Text.try_compact()` create an independent copy.
  - `Text.range(s, e)` / `Text.try_range(s, e)` return owning `Text` retaining shared backing; `Text.try_into_bytes(self) -> Result[Bytes, Self]` recovers the unique underlying buffer without copying when unshared and full-span.
- **`TextBuilder`:** Affine mutable UTF-8 buffer (`new`, `from_bytes`, `reserve`/`try_reserve`, `append`/`try_append`, `append_within`/`try_append_within` for duplicating an already-formatted range in place, `into_bytes`, and `freeze`/`try_freeze` returning actual builder on refusal).
- **Owned text interpolation:** `f"count={count}, sum={sum}"` renders fields left-to-right via `Display` and returns owned `Text` (aborting on OOM at the first refusal without running later fields). For recoverable allocation, use `text.try_build(fn(b) { ... }) -> Result[Text, AllocationError]`.

## I/O and formatting

- **Minimal write vs. completion:**
  - `std.io.Write`: `type Error; fn write_all(self: mut Self, input: ByteView) -> Result[void, Self.Error]` (a byte destination for printing needs only `Write`, never `flush`).
  - `std.io.Output: Write`: adds explicit `fn flush(self: mut Self) -> Result[void, Self.Error]`.
  - [`std.io.ProgressWrite`](#exact-write-progress): separate from `Write` and `Output`; reports the accepted prefix on both success and error.
- **Formatting:**
  - `std.io.write_i64` and `std.io.write_u64` render one ordinary base-ten integer
    to a `mut W` for `W: Write`. They call `write_all` once with the decimal bytes
    (no leading zeros except the value zero, no plus sign or newline). They
    allocate no heap storage, do not flush or retry, and return the sink's actual
    `W.Error` on failure. The request borrows the formatter's temporary storage
    only for the call; the result does not retain that request.
  - `std.fmt.Debug` streams diagnostic UTF-8 to any `io.Write` sink; `std.fmt.bytes(view)` formats raw bytes as `b"..."` with hex escapes.
- **Bounded filesystem input:** `std.io.read_file(path: ByteView, max_bytes: int)`
  returns `Result[Bytes, IoError]`. The Unix path boundary takes bytes without
  normalization; a `TextView` passes `.as_bytes()`. After ordinary argument
  evaluation, the operation rejects a negative or unaddressable limit with
  `.TooLarge`, then embedded NUL with `.InvalidPath`, before opening a file.
  `read_file` and `read_stdin` read at most the supplied limit plus one detection
  byte. Exactly the limit is allowed; a detected excess returns `.TooLarge`.
  Opening and reading can return `.Open` and `.Read` respectively. Neither call
  returns a partial input owner on failure, and the result does not borrow the path.
- **Streaming standard input:** `std.io.stdin()` supplies a handle to process
  stdin, not an owned file descriptor. `read_into(buffer: mut Slice[u8])`
  returns `Result[int, IoError]`. The buffer is initialized and exclusively
  borrowed for the call. A successful read replaces only the returned prefix;
  it may be short, and zero on a nonempty offer indicates EOF. Empty offers
  return zero without I/O. Interrupted reads are retried; other host read
  failures return `IoError.Read`. The handle retains no buffer loan.
- **Standard output:** Plain `stdout()` and `stderr()` provide `Write`.
  A successful write has been accepted by the host stream; Vero does not retain
  a pending standard-stream buffer for later exit cleanup. This does not
  exclude OS buffering or promise durability. For buffering across calls, use
  an explicit writer with its own [completion contract](04-control-and-errors.md#explicit-external-completion).
- **Hosted `main`:** Returns `void`, `i64`, `Result[void, E]`, or
  `Result[i64, E]`. Returning does not implicitly drain, flush, or retry
  output, on either success or failure. On `Err`, the runtime reports the
  error type/variant to stderr without allocating, performs normal cleanup,
  and exits nonzero. Already accepted output is not undone.

### Exact write progress

```vero
pub trait ProgressWrite {
    type Error: Sized
    fn write_some(self: mut Self, input: ByteView) -> (int, Result[void, Self.Error])
}

pub enum WriteStop[E] { Sink(E), NoProgress }
pub struct WriteFailure[E] { pub accepted: int, pub cause: WriteStop[E] }

pub fn write_all_progress[W: ProgressWrite](writer: mut W, input: ByteView)
    -> Result[void, WriteFailure[W.Error]]
```

`write_some` returns the length of the exact contiguous prefix accepted from
*this* offer, between zero and `input.len()` inclusive. It may return short
success, or an error after accepting some or all of the bytes. In a buffered
writer, advancing a drain of earlier pending bytes does not count as accepting
new input. Acceptance does not imply that bytes reached the underlying sink.
The input is not modified; its fresh request loan cannot outlive the call,
including in writer state or an error. Independent loans allowed by `Error`
are unaffected.

`write_all_progress` repeatedly offers the unaccepted suffix. It skips an
empty request, continues after positive short success, and stops at the first
error even if that offer accepted its entire slice. Its failure reports the
cumulative accepted prefix of the original request and the actual sink error
in `.Sink`. A nonempty offer returning zero with `Ok` stops with `.NoProgress`
rather than spinning. An out-of-range count violates the writer contract and
traps before it can be used as a cursor. Neither operation flushes, undoes
accepted bytes, or promises the error permits retry. A caller that retries
keeps the actual logical writer state and offers only the unaccepted suffix.

The [resumable hosted report](../specimens/numeric-report/application/README.md#resume-the-same-encoded-report)
uses `Write` to format once, then uses `ProgressWrite` to send the encoded
bytes. After an error that accepted the entire report there is nothing to
resend, but the error still requires a decision. A separate completion
operation may fail even with no more report bytes to offer. Its retry policy
belongs to the actual writer; neither acceptance nor flush proves durability.

### Text presentation and exact output

`std.fmt` defines a text-only output boundary:

```vero
pub trait TextSink {
    type Error: Sized
    fn write_text(self: mut Self, text: TextView) -> Result[void, Self.Error]
}

pub trait Display {
    fn display[S: TextSink](self: ref Self, sink: mut S) -> Result[void, S.Error]
}
```

A text fragment is borrowed only for the call; the sink cannot make its fresh
request loan survive in sink state or its error. The error can retain independent
state allowed by its type. `Display` borrows the value, writes validated fragments,
and must return the actual sink error without retrying or suppressing it. That
is a formatter contract, not a purity or allocation-free requirement.
Standard `TextView` and `Text` display their exact UTF-8 bytes; integers use decimal
without padding or a newline, and booleans use `true` and `false`.

`std.fmt.hex(value: u64, min_digits: u8 = 1) -> Hex` is a presentation
adapter, not an owned string. It stores its scalar arguments by value.
Its `Display` emits unsigned lowercase hexadecimal without a prefix, at
least one digit, and enough leading zeros to reach `min_digits`. Zero
means no additional padding; padding never truncates significant digits.
This counts ASCII digits, not the width of a field including its prefix or
other text. Construction and rendering of `Hex` allocate no heap storage;
rendering uses bounded scratch independent of the padding width. It stops on the first sink
refusal and returns that error unchanged. Fragment boundaries are not a
public contract. An application can add a literal `0x` or implement
`Display` for a [structured diagnostic](../specimens/fixed-page/README.md#rendering-a-bad-tag)
without another interpolation mode.

`Display` does not supply a field width or promise repeatable, effect-free
rendering. To know the width before writing, use a presentation whose size
follows from the value, or render once into storage and measure the result.
The [aligned tag report](../../examples/fixed-page/aligned_tags.vro) uses a
bounded printable ASCII field; it does not define Unicode column widths.

`print_to` borrows the caller's writer for the call and routes text through
its `Write` implementation. It needs no `TextSink` implementation on the writer,
and uses `Write` even if the writer also implements `TextSink`. For each
nonempty fragment it calls `Write.write_all` with the exact UTF-8 bytes, without
copying them into an assembly buffer. Neither that request loan nor the
adapter's temporary writer reborrow survives the call. The result carries the
actual `W.Error`, including any independent loans that `Write` allows. The
caller keeps the actual updated writer whether the call succeeds or fails.

`print` selects stdout; `print_or_exit` is the explicitly fatal stdout
convenience. All three take the same shared pack
and named-only formatting options. For example:

```vero
fn print_to[W: io.Write, ...T: fmt.Display](
    writer: mut W, values: ...ref T, sep: TextView = " ", end: TextView = "\n",
) -> Result[void, W.Error]

print_to(mut output, width, "x", height, sep: "", end: "")?
```

All written arguments are prepared before rendering, in written order, just as
for other calls. Render values left to right. After each successful value except
the last, emit `sep` before rendering the next. Emit `end` on success, even with
an empty pack. No empty fragment calls the writer. The adaptation does not
allocate for assembly, add erased dispatch, or flush. The first refusal
stops rendering and returns the writer's error unchanged, even if the writer
accepted all bytes of that fragment.
Earlier output is not rolled back, and even a prefix ending inside a UTF-8 scalar
can survive. A fragment error is not a whole-report retry position. For resumption,
retain an encoded owner and an exact progress cursor separately.

`f"..."` remains owned interpolation: it evaluates and renders each field before
starting the next one. Its text-builder sink uses hosted append, so allocation
refusal terminates immediately. `TextBuilder` can also be used as a `TextSink`
with `AllocationError` via `try_append`, when a caller wants to recover. Choosing
owned interpolation and then printing is not a semantics-preserving replacement
for direct output: it may allocate, and rendering finishes before any output.
