# Backend, Interop, and Roadmap

## Backend and interop stance

The language may target a Mojo/MLIR-style backend, but the backend strategy should remain separate from the language identity.

This document covers:

- frontend/runtime boundaries
- lowering strategy
- early interop priorities
- implementation phases
- open questions and next actions

## Initial architecture hypothesis

- **Frontend:** Written in Mojo. Custom parser, AST, type checker, borrow/ownership checker.
- **Backend (Compilation):** The initial backend will compile Kero AST directly into Mojo code (`.mojo` files).
- **Compilation:** The compiled code is handed off to the Mojo compiler (`mojo build`), leveraging its existing MLIR lowering, SIMD optimization, and GPU pipelines.

This "Kero -> Mojo -> MLIR" pipeline lets Kero focus on language semantics and tooling — ownership, regions, errors, capabilities, syntax, diagnostics — while using Mojo/MLIR for the hardware backend path.

### Mojo 1.0 beta status (as of May 2026)

Mojo 1.0.0b1 shipped May 7 2026. Key changes affecting Kero:

- `fn` is deprecated; `def` is the standard function keyword (non-raising semantics)
- `UnsafePointer` is non-null by default; use `Optional[UnsafePointer[...]]` for nullable pointers
- `NDBuffer` removed; replaced by `TileTensor` (compile-time memory layout)
- Bounds checking on by default (CPU); negative indexing removed
- Unified closures: stateless closures auto-lift, `ref` capture, `thin` function effect
- Conditional conformance to traits confirmed in Mojo's type system
- Apple Metal fully capable (print, dynamic threadgroup memory, M5 MMA intrinsics)
- NVIDIA B300 (sm_103a) and AMD MI250X added to GPU targets
- CPU `DeviceContext` is now stream-ordered (NUMA-aware dispatch path)

Final 1.0 and open-source compiler targeted for fall 2026. The compiler open-sourcing is critical for Kero's backend pass customization (region lowering, source-mapped stack traces).

See `ai/research/mojo.md` for full analysis.

## Backend capabilities inherited from Mojo

If Kero targets Mojo, it can reuse these backend capabilities instead of reimplementing them:

### C ABI Interop
- `external_call` — compile-time FFI calls to C functions
- `OwnedDLHandle` — runtime dynamic loading (dlopen)
- `abi("C")` effect — mandatory for callbacks and struct-passing
- `mojo-bindgen` — community tool for auto-generating bindings from C headers

### Struct Layout Control
- `@align(N)` — control memory alignment (must be power of 2)
- `@register_passable` — pass small types via registers (not pointer)
- `@register_passable("trivial")` — bit-copyable types, no custom lifecycle
- `@value` — synthesize lifecycle methods (init, copy, move, drop)
- `offset_of` — reflection API for field offsets
- Automatic padding — compiler handles field padding based on target architecture

### SIMD
- `SIMD[dtype, size]` — maps directly to hardware SIMD registers
- `vectorize` algorithm — high-level data-parallel execution
- `LayoutTensor` — compile-time multi-dimensional memory layout
- `TileTensor` — compile-time memory layout with vectorized access
- Numeric types based on SIMD — most numeric operations are SIMD by default

### GPU Support
- Apple Metal — fully capable (print, dynamic threadgroup memory, M5 MMA intrinsics)
- NVIDIA B300 (sm_103a) and AMD MI250X added to GPU targets
- CPU DeviceContext is stream-ordered (NUMA-aware dispatch path)

### Compile-Time Metaprogramming
- `comptime if/for/assert` — compile-time conditionals, loops, assertions
- Parameters vs arguments — `[]` for compile-time, `()` for runtime
- Reflection — inspect types, fields, methods at compile time
- Conditional conformance — `List[T] as Eq where T: Eq`

## Kero frontend responsibilities

These are language-level semantics Kero must define and enforce before lowering to the backend:

| Feature | Mojo | Kero |
|---------|------|------|
| Ownership | Borrowed by default; `owned`/`inout` explicit | Borrow-by-default, `mut`/`owned` explicit, invisible lifetimes |
| Regions | None | First-class `using region` blocks (ambient allocator) |
| Allocation | Implicit | Tracked capability; `@no_alloc` enforced |
| Pattern matching | Basic `match` | Exhaustive, ADT destructuring, guards |
| Error handling | Exceptions | `Result[T, E]` / `T!E` + `?` (also on `Optional`) |
| Concurrency | `Task` + `await` | `TaskGroup` + `async let` + channels |
| Source maps | MLIR `!DILocation` | Must emit from backend pass |
| FFI | `external_call` + `abi("C")` | `extern "C"` keyword + type mapping table |

## Mojo interop stance

Kero should be able to call Mojo code without requiring Mojo libraries to satisfy every Kero guarantee. Mojo interop is an explicit boundary between languages with different semantics.

Kero guarantees apply to:

- Kero code
- generated Mojo emitted from checked Kero code
- foreign functions whose contracts are declared or checked

Ordinary imported Mojo code may allocate, raise, retain references, mutate global state, or rely on semantics Kero does not model. That should be acceptable and should not make normal imports unusable. Tooling should make the boundary visible rather than pretending the imported code has Kero semantics.

For stricter use cases, Kero can support optional contracts on Mojo imports:

```text
extern "mojo" fn dot(a: Span[F32], b: Span[F32]) -> F32
    @no_alloc
```

Those contracts are promises at the interop boundary unless the compiler can verify them. The base language should preserve practical Mojo ecosystem access. Later tooling may use Mojo metadata or compiler support to verify contracts, improve diagnostics, or optimize wrappers, but general Mojo source analysis is not a core language requirement.

The same boundary model applies to C ABI and other foreign code: imports are opaque unless annotated, annotations are contracts, and safe Kero wrappers restore Kero semantics at the API edge.

## Type mapping reference

| Kero | C | Mojo |
|------|---|------|
| `Int` | `ssize_t` / `intptr_t` | `Int` |
| `UInt` | `size_t` / `uintptr_t` | `UInt` |
| `I32` | `int32_t` | `Int32` |
| `I64` | `int64_t` | `Int64` |
| `F32` | `float` | `Float32` |
| `F64` | `double` | `Float64` |
| `Bool` | `_Bool` | `Bool` |
| `RawPtr[T]` | `T*` | `UnsafePointer[T]` |
| `RawPtr[T]?` | `T*` (nullable) | `Optional[UnsafePointer[T]]` |
| `Str` | `const uint8_t*, size_t` (validated UTF-8 view) | `Span[Byte, ...]` |
| `[Byte]` / `Span[T]` | `T*, size_t` (raw, no validity) | `Span[T, ...]` |
| `Box[T]` | N/A (manual) | `Arc[T]` or manual |
| `String` | N/A | N/A (not FFI-safe) |

See `ai/research/ffi-and-type-mapping.md` and `ai/research/mojo-internals.md` for full analysis.

## Keep implementation scope narrow at first

Start with:

- A compiler written in Mojo.
- parser
- formatter
- AST
- basic type checker
- structs/enums/functions
- pattern matching
- `Result` / `Option`
- ownership + borrows in a minimal form
- backend emitting valid Mojo source code
- basic CLI build/run/test/fmt/check wrapping the `mojo` CLI.

Do not start with:

- full macro system
- full actor runtime
- giant package ecosystem
- advanced compile-time metaprogramming
- complicated capability/effect calculus

## Open questions to resolve early

1. ~~How visible should allocation be in the language and tooling?~~ → Resolved: allocation is a tracked capability. Ambient heap allocator by default; `region` shadows it; `@no_alloc` makes allocation a compile error. See [spec/memory.md §1](spec/memory.md).
2. How tightly coupled should the language be to Mojo or MLIR?
3. What interop is essential early: C, Python, Mojo, GPU kernels? → Partially resolved: C via `extern "C"`; Mojo interop should be allowed as a visible foreign boundary; GPU likely via Mojo.
4. ~~What syntax choices are fixed vs provisional?~~ → Resolved: syntax decisions documented in spec/.
5. ~~How much type inference is desirable before clarity suffers?~~ → Resolved: Rust model (explicit at boundaries, inferred locally); lifetimes never user-visible. See spec/syntax.md §Type Inference.
6. ~~Decide async marker position (task `mirz`).~~ → Resolved: `fn foo() async -> T` (after params, before arrow; Swift-style).

## Targeted research plan

All tracks completed. See `ai/research/` for full analysis.

### Track A: ownership ergonomics ✅
- Decision: borrow-by-default, Morphic-inspired local inference

### Track B: concurrency ✅
- Decision: structured concurrency (TaskGroups), explicit await, channels

### Track C: effects ✅
- Decision: capability-passing for v0, effect handlers deferred to v1+

### Track D: toolchain UX ✅
- Decision: Go-style CLI, MoonBit-inspired testing, Elm-style diagnostics

### Track E: diagnostics ✅
- Decision: Elm/Rust model, stable diagnostic codes, fix-its

## Suggested implementation phases

### Phase 1: design foundation

Deliver:

- language constitution
- syntax draft
- memory model draft
- tooling manifest
- backend draft
- 10-20 core example programs

### Phase 2: prototype frontend

Deliver:

- lexer/parser
- AST
- formatter
- pretty-printer
- basic error reporting
- project CLI skeleton

### Phase 3: semantic core

Deliver:

- name resolution
- type checker
- enums/ADTs
- pattern matching + exhaustiveness
- `Result` / `Option`
- trait/protocol basics

### Phase 4: memory and safety

Deliver:

- ownership model prototype
- borrow checking or equivalent analysis
- destruction/drop semantics
- region block prototype
- unsafe boundary syntax and checks

### Phase 5: runtime/tooling loop

Deliver:

- package/build/test/fmt/check/lint commands
- basic language server
- doc generation
- test runner
- benchmark support

### Phase 6: backend and interop

Deliver:

- Mojo backend pass
- mapping Kero regions to Mojo lifetimes/pointers
- mapping Kero protocols to Mojo traits
- wrapping the `mojo` CLI for build/run pipelines
- source-mapped stack traces: panic and error backtraces must map to `.kero` source lines, not Mojo IR lines. MLIR already supports `!DILocation` on all ops — the Mojo backend pass must emit location metadata. This is a design requirement, not an afterthought: it is hard to retrofit once the backend is built.

### Phase 7: usability validation

Deliver:

- human DX tests
- agent-secondary tests
- maintenance/refactor benchmarks
- diagnostics iteration

## Immediate next actions

1. Define diagnostics and tooling MVP (CLI shape, exact build/run commands).
2. Define allocation visibility and advanced region boundaries.
3. Decide exact Mojo interop syntax and boundary-contract conventions.
4. Formalize type inference boundaries and syntax stability.

## Most important design bets so far

See `docs/constitution.md` for the authoritative list.
