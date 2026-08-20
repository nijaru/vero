# FFI and Type Mapping

Status: absorbed into [spec/syntax.md §FFI](../../docs/spec/syntax.md#ffi-foreign-function-interface) + [backend.md §Type mapping](../../docs/backend.md#type-mapping-reference)

## Mojo C ABI Support (2026)

Mojo v1.0b1 provides three FFI mechanisms:

1. **`external_call`** — compile-time resolved FFI calls
2. **`OwnedDLHandle`** — runtime dynamic loading (dlopen)
3. **`abi("C")` function effect** — required for callbacks and struct-passing to prevent silent ABI corruption

Community tool `mojo-bindgen` auto-generates Mojo wrappers from C headers using libclang.

Known issues: structs >16 bytes have ABI edge cases on Linux x86_64.

## Zig C ABI

Zig uses a `CallingConvention` tagged union:
- `callconv(.c)` for C ABI
- Target-specific: `callconv(.{ .x86_64_sysv = .{} })`
- Modular design with override payloads

## Type Mapping: Kero → C → Mojo

| Kero | C | Mojo | Notes |
|------|---|------|-------|
| `I8` | `int8_t` | `Int8` | |
| `I16` | `int16_t` | `Int16` | |
| `I32` | `int32_t` | `Int32` | |
| `I64` | `int64_t` | `Int64` | |
| `U8` | `uint8_t` | `UInt8` | |
| `U16` | `uint16_t` | `UInt16` | |
| `U32` | `uint32_t` | `UInt32` | |
| `U64` | `uint64_t` | `UInt64` | |
| `F32` | `float` | `Float32` | |
| `F64` | `double` | `Float64` | |
| `Bool` | `_Bool` | `Bool` | |
| `RawPtr[T]` | `T*` | `UnsafePointer[T]` | FFI-safe |
| `RawPtr[T]?` | `T*` (nullable) | `Optional[UnsafePointer[T]]` | null = None |
| `Str` | `const uint8_t*, size_t` (validated UTF-8) | `Span[Byte, ...]` | fat pointer |
| `[Byte]` / `Bytes` | `uint8_t*, size_t` (raw) | `Span[Byte]` | raw buffer |
| `String` | N/A | N/A | Not FFI-safe — use `Str` or `[Byte]` |

## Recommendation

### FFI boundary

```kero
# Import C functions
extern "C" fn strlen(s: RawPtr[Byte]) -> U64
extern "C" fn malloc(size: U64) -> RawPtr[Byte]
extern "C" fn free(ptr: RawPtr[Byte])

# Call C from Kero
fn get_c_string_len(s: RawPtr[Byte]) -> U64:
    return strlen(s)

# Expose Kero to C
extern "C" fn kero_process(data: RawPtr[Byte], len: U64) -> I32:
    let slice = unsafe: Span[Byte].from_raw_parts(data, len)
    return process(slice)
```

### Key design decisions

1. **`extern "C"`** marks FFI functions — explicit, familiar
2. **`RawPtr[T]`** is the FFI pointer type — unsafe, non-null by default
3. **`String` is not FFI-safe** — convert to `Str` (validated) or `[Byte]` (raw) for C interop
4. **Structs must be `#[repr(C)]`** or equivalent for FFI — Kero should have a `@c_layout` attribute
5. **Kero borrows map to C pointer+length pairs** — fat pointers at the boundary
6. **FFI functions are implicitly `unsafe`** — no borrow checking across FFI boundary

### Mojo backend lowering

Kero `extern "C"` functions lower to Mojo's `external_call` or `@export(abi="C")`. The type mapping table above drives the lowering pass.

## Sources

- Mojo C interop: https://krun.pro/mojo-c-interop/
- Mojo FFI: https://mojolang.org/docs/std/ffi/
- mojo-bindgen: https://forum.modular.com/t/mojo-bindgen-automatic-c-binding-generation-for-mojo/2998
- Zig calling conventions: https://github.com/ziglang/zig/pull/21697
- FFI best practices: https://swenotes.com/2025/09/25/foreign-function-interfaces-ffi-a-practical-guide-for-software-teams/
- Safe FFI: https://ori-lang.com/proposals/approved/ffi-boundary-safety-proposal/
