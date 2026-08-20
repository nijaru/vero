# String Model

Status: research complete → absorbed into [spec/syntax.md §Strings](../../docs/spec/syntax.md#strings)

> **Note:** Kero adopted a **three-type** split (`String` / `Str` / `[Byte]`), generalizing this research's two-type Rust model. The table below is updated to the settled design.

## Design Decisions

### UTF-8 only

All strings are UTF-8 encoded. No UTF-16, no Latin-1, no encoding ambiguity.

```kero
let name = "Alice"  # UTF-8 encoded
```

### Three string/byte types

Generalizes Rust's `String` / `str` split with an explicit raw-byte type:

| Type | Description | Ownership |
|------|-------------|-----------|
| `String` | Owned, growable, heap-allocated, UTF-8 validated | Yes |
| `Str` | Borrowed, validated UTF-8 view | No |
| `[Byte]` | Raw byte buffer (no validity guarantee) | depends |

Separating `Str` (validated text) from `[Byte]` (raw bytes) prevents accidentally handing bytes to a text API.

```kero
# Owned string
let name = String.new("Alice")

# Borrowed view (parameter type)
fn greet(name: Str):
    print(f"Hello, {name}")

# Works with both
greet(name)          # String auto-borrows to Str
greet("literal")     # string literal is Str
```

### String literals are `Str`

String literals are compile-time constants, not heap allocations. They're typed as `Str`.

```kero
let greeting: Str = "hello"  # not String
```

### `String` is the mutable/owned type

When you need to own, modify, or dynamically build a string:

```kero
var buffer = String.new()
buffer.append("hello")
buffer.append(" ")
buffer.append("world")
# buffer is "hello world"
```

### FFI boundary

`String` is NOT FFI-safe. Use `Str` (validated UTF-8) or `[Byte]` (raw) for C interop — both map to `const uint8_t*, size_t`.

```kero
extern "C" fn c_print(data: RawPtr[Byte], len: U64) -> I32

fn print_to_c(s: Str):
    c_print(s.ptr, s.len)
```

### No negative indexing

```kero
let last = s[s.len - 1]   # correct
# let last = s[-1]        # compile error
```

### Byte vs character access

Indexing is byte-based, not character-based. Grapheme cluster access is a library function.

```kero
let s = "café"
s[0]   # 'c' (byte 0)
s[3]   # 'é' starts at byte 3 (2-byte UTF-8 sequence)
# s.len is 5 (bytes), not 4 (characters)
```

## Comparison with Other Languages

| Language | Owned | Borrowed | UTF-8 | Notes |
|----------|-------|----------|-------|-------|
| Rust | `String` | `&str` | Yes | Two types, well-understood |
| Go | `string` | (same) | Yes | Immutable, no distinction |
| Python | `str` | (same) | Yes | Immutable, GC-managed |
| C++ | `std::string` | `std::string_view` | No | Encoding chaos |
| Zig | `[]const u8` | (same) | No | Raw bytes, no string type |
| Mojo | `String` | `StringSlice` | Yes | Similar to Rust |

## Recommendation

**Adopted: `String` / `Str` / `[Byte]` three-type split with UTF-8 enforcement.**

- `String` — owned, growable, heap-allocated, UTF-8 validated
- `Str` — borrowed view, UTF-8 validated, zero-cost
- `[Byte]` — raw bytes, no validity guarantee
- String literals are `Str` (no allocation)
- Byte indexing (not character indexing)
- FFI uses `Str` or `[Byte]` (maps to `const uint8_t*, size_t`)

## Sources

- Rust strings: https://doc.rust-lang.org/stable/book/ch08-02-strings.html
- Go strings: https://go.dev/blog/strings
- String design for new language: https://zenn.dev/mod_poppo/articles/strings-for-new-language
- UTF-8 validation: https://viralinstruction.com/posts/utf8/
