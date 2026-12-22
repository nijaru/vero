# Vero

Vero is a compiled, memory-safe systems programming language designed for
proportional complexity. Simple tools read like straightforward code, while
zero-copy views, explicit error handling, and CPU/GPU data-parallelism scale
without lifetime annotations or a garbage collector.

```vero
fn split_host(endpoint: Str) -> (Str, Str) from endpoint {
    endpoint.split_once(":") ?? (endpoint, "80")
}

fn main() {
    let (host, raw_port) = split_host("api.example.com:8080")
    let port = u16.parse(raw_port) catch _ => 80
    print(host, port)?
}
```

`Str` is a borrowed UTF-8 view. The `from endpoint` clause tells the compiler
and callers that the returned slices depend on `endpoint`—zero copies, no `'a`
lifetime parameters.

The same language scales to data-parallel compute. Because `Simd[T, 1]` is `T`,
one generic function runs on both scalars and wide vectors:

```vero
import std.simd.Simd

fn dot[const N: int](a: Simd[u8, N], b: Simd[u8, N]) -> i32 {
    (a.widen[i32]() * b.widen[i32]()).reduce_sum()
}

fn main() {
    let scalar = dot(3u8, 4u8)
    let vector = dot(Simd.from([1u8, 2, 3, 4]), Simd.from([10u8, 20, 30, 40]))
    print(scalar, vector)?
}
```

## Key ideas

- **Mutable value semantics and dependent views.** Parameters read by default,
  mutate in place with `mut`, and transfer ownership with `take`. Zero-copy
  views (`Str`, `Span[T]`, `MutSpan[T]`, `Mut[T]`) are checked from public
  signatures alone.
- **Explicit errors and traps.** Recoverable failures are typed values
  (`T ! E`) propagated with `?` or handled with `catch`. Broken invariants
  abort explicitly at the call site via `.or_trap()` or `trap()`.
- **Defined numerics and legible cost.** Integer arithmetic is checked in every
  build mode. Scalar and SIMD conversions share three methods: `widen[D]()`
  (statically lossless), `exact[D]()` (fallible), and `round_to[D]()` (IEEE
  rounding). Copies, allocations, and blocking stay visible at the call site.
- **Check-once generics and unified tooling.** Generics check once against
  declared bounds. `vero check`, `vero fmt`, `vero test`, `vero inspect`, and
  `vero lsp` all read the same checked program.
- **CPU and GPU compute.** Portable SIMD (`1..=64` lanes) and explicit GPU
  kernels compile through MLIR/LLVM, Metal, Vulkan/SPIR-V, and CUDA.

## Quick start

Checking, formatting, inspection, and LSP require **Rust 1.99+** and Cargo.
Compiling and running native programs additionally requires **LLVM 23** with
MLIR (`mlir-translate`, `llvm-link`, `opt`, `clang`, `llvm-ar`) on `PATH` or
via `LLVM_BIN_DIR` (see [CONTRIBUTING.md](CONTRIBUTING.md#prerequisites) for
platform install instructions).

```sh
git clone https://github.com/nijaru/vero.git
cd vero
cargo install --locked --path .
```

Create and run a new package:

```sh
vero init hello
cd hello
vero run
vero test
```

Common commands:

- `vero check [path]` — type- and borrow-check a file or package (`--all` includes unimported modules).
- `vero build [--opt 0|2]` — build a native binary (default `--opt 2`).
- `vero fmt [--check]` — format Vero source files.
- `vero inspect --public` / `--api` — print a package's public interface as text or JSON.
- `vero lsp` — run the language server over stdio ([editor setup](editors/README.md)).

## Platform support

Vero `0.0.1` is experimental and under active development. Syntax, standard
library APIs, and tooling change freely before `1.0`.

| Target | Status |
| --- | --- |
| Native CPU (macOS arm64, Linux x86-64) | Qualified with LLVM 23 |
| Metal (Apple Silicon) | Tested on hardware |
| Vulkan (Linux) | Tested on Mesa Lavapipe (software) |
| CUDA and hardware Vulkan | Experimental; not hardware-qualified |

## Documentation

- [Learn Vero](docs/guide/README.md) — six-chapter guided tutorial
- [Language specification](docs/spec/README.md) — authoritative semantics
- [Standard library](docs/stdlib/README.md) — module APIs, costs, and failure contracts
- [Examples](examples/README.md) — single-file scripts and multi-module packages
- [Editor setup](editors/README.md) — `vero lsp`, Zed, and VS Code
- [Contributing](CONTRIBUTING.md) — building from source and running tests

## License

Vero is licensed under the [Apache License 2.0](LICENSE).
