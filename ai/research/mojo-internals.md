# Mojo Internals: What Kero Gets for Free

Status: research complete

## What Mojo Already Provides

### C ABI Interop
- **`external_call`** — compile-time FFI calls to C functions
- **`OwnedDLHandle`** — runtime dynamic loading (dlopen)
- **`abi("C")` effect** — mandatory for callbacks and struct-passing
- **`mojo-bindgen`** — community tool for auto-generating bindings from C headers
- **ABI edge cases** — structs >16 bytes have issues on Linux x86_64 (known bug)

### Struct Layout Control
- **`@align(N)`** — control memory alignment (must be power of 2)
- **`@register_passable`** — pass small types via registers (not pointer)
- **`@register_passable("trivial")`** — bit-copyable types, no custom lifecycle
- **`@value`** — synthesize lifecycle methods (init, copy, move, drop)
- **`offset_of`** — reflection API for field offsets
- **Automatic padding** — compiler handles field padding based on target architecture

### SIMD
- **`SIMD[dtype, size]`** — maps directly to hardware SIMD registers
- **`vectorize` algorithm** — high-level data-parallel execution
- **`LayoutTensor`** — compile-time multi-dimensional memory layout
- **`TileTensor`** — compile-time memory layout with vectorized access
- **Numeric types based on SIMD** — most numeric operations are SIMD by default
- **GPU support** — Apple Metal, NVIDIA B300 (sm_103a), AMD MI250X

### Compile-Time Metaprogramming
- **`comptime if/for/assert`** — compile-time conditionals, loops, assertions
- **Parameters vs arguments** — `[]` for compile-time, `()` for runtime
- **Reflection** — inspect types, fields, methods at compile time
- **Conditional conformance** — `List[T] as Eq where T: Eq`

### Memory Management
- **Ownership model** — move semantics, `owned`, `borrowed`, `inout` conventions
- **`UnsafePointer[T]`** — non-null by default
- **`Optional[UnsafePointer[T]]`** — nullable pointers (niche optimization)
- **Bounds checking** — on by default (CPU)
- **No negative indexing** — removed in 1.0

## What Kero Needs to Add on Top

### Region System
Mojo doesn't have first-class regions/arenas. Kero needs:
- `region` blocks with lexical lifetime
- `in region` allocation syntax
- Non-escaping rule enforcement
- Region-aware borrow checking

### Ownership Ergonomics
Mojo's ownership is explicit (`owned`, `borrowed`, `inout`). Kero wants:
- Borrow-by-default for parameters
- `mut`/`owned` explicit
- Local borrow inference (Morphic-inspired)

### Pattern Matching
Mojo has basic `match` but Kero needs:
- Exhaustive pattern matching
- ADT/enum destructuring
- Guard clauses
- Or-patterns

### Error Handling
Mojo raises exceptions. Kero wants:
- `Result[T, E]` type
- `?` operator for propagation
- Typed error composition

### Structured Concurrency
Mojo has `Task` and async. Kero wants:
- `TaskGroup` (nurseries)
- Channels (MPSC)
- Region-aware task spawning

### Source-Mapped Stack Traces
MLIR supports `!DILocation` metadata. Kero's backend pass must emit location metadata so panic/error backtraces map to `.kero` source lines, not Mojo IR.

## What Kero Can Lower Directly

| Kero Construct | Mojo Equivalent | Notes |
|----------------|-----------------|-------|
| `let x: I32 = 5` | `var x: Int32 = 5` | Direct mapping |
| `fn foo(a: I32) -> I32` | `def foo(a: Int32) -> Int32` | Direct mapping |
| `struct Point` | `struct Point` | Direct mapping |
| `enum Option[T]` | `struct Option[T]` | Mojo uses structs for optionals |
| `Vec[F32]` | `List[Float32]` | Direct mapping |
| `RawPtr[T]` | `UnsafePointer[T]` | Direct mapping |
| `region scratch:` | Custom lowering | Needs region runtime |
| `match expr:` | `match expr:` | Similar syntax |
| `await task` | `await task` | Direct mapping |
| `unsafe:` | `unsafe:` | Direct mapping |
| `comptime if` | `comptime if` | Direct mapping |

## Implications for Kero Design

1. **Don't reimplement what Mojo provides** — SIMD, struct layout, C ABI, GPU support are all free
2. **Focus Kero innovation on regions, ownership ergonomics, pattern matching, error handling** — these are the differentiators
3. **Source maps are critical** — must be designed into the backend pass from day one
4. **Type mapping is mostly 1:1** — the mapping table in ffi-and-type-mapping.md is the reference

## Sources

- Mojo SIMD: https://mojolang.org/nightly/docs/std/builtin/simd/SIMD/
- Mojo struct layout: https://mojolang.org/docs/reference/decorators/align/
- Mojo @register_passable: https://mojolang.org/nightly/docs/std/builtin/value/RegisterPassable/
- Mojo TileTensor: https://www.modular.com/blog/tiletensor-part-1-safer-more-efficient-gpu-kernels
- Mojo LayoutTensor: https://mojolang.org/docs/manual/layout/tensors/
- Mojo reflection: https://mojolang.org/docs/manual/metaprogramming/reflection/
