# Vero

*In vero, veritas*

A native language for scalable software.

[Quick start](#quick-start) · [Learn Vero](docs/guide/README.md) · [Specification](docs/spec/README.md) · [Standard library](docs/stdlib/README.md) · [Examples](examples/README.md) · [Contributing](CONTRIBUTING.md)

Vero is a general-purpose native programming language for CLI tools, libraries,
concurrent services, and data-parallel CPU/GPU compute. This repository contains
the compiler, standard library, language server (`vero lsp`), and documentation.

**The complexity a programmer encounters should be proportional to the problem
they are solving.** Simple tools should read like straightforward code, without
choosing a scheduler or writing lifetime annotations. Demanding code should
scale to zero-copy views, explicit allocation, concurrency, and wide SIMD or GPU
kernels in the same language—with mutation, ownership, failure, and cost visible
from public signatures alone.

> *Vero `0.0.1` is experimental and under active development. Syntax, standard
> library APIs, and tooling change freely before `1.0`.*

## Why Vero?

- **Safe and zero-copy without lifetimes.** Functions read by default, mutate in
  place with `mut`, and transfer ownership with `take`. Dependent views (`Str`,
  `view [T]`, `view mut [T]`, `Mut[T]`) track backing storage through `from`
  clauses. A parameter `xs: [T]` borrows a range without copying elements.
  A `Cursor[Item]` can use [`lends(...)`](docs/spec/02-ownership-and-borrowing.md#lending-clauses)
  to say which backing survives the next step.
- **Explicit errors and defined numerics.** Recoverable failures are typed
  values (`T ! E`) propagated with `?` or handled with `catch`; broken invariants
  trap explicitly via `.or_trap()` or `trap()`. Integer arithmetic is checked in
  every build mode, and scalar and SIMD conversions share `widen.[D]()`,
  `exact.[D]()`, and `round_to.[D]()`.
- **One language from scalars to GPUs.** `Simd[T, 1]` is `T`, so one generic
  formula works on scalars and vectors (`1..=64` lanes). Device support
  depends on the operation and [target](#platform-support); strict placement
  never silently substitutes a CPU implementation.
- **One checked program for people and tools.** Generics check once against
  their declared bounds. `vero check`, `vero test`,
  `vero inspect --api`, and `vero lsp` all report the same checked semantics.

## At a glance

Dependent views let functions slice and return borrowed data without copying or
introducing lifetime parameters. Recoverable errors stay explicit values:

```vero
fn split_host(endpoint: Str) -> (Str, Str) from endpoint {
    return endpoint.split_once(":") ?? (endpoint, "80")
}

fn main() {
    let (host, raw_port) = split_host("api.example.com:8080")
    let port = u16.parse(raw_port) catch _ => 80
    print(host, port)?
}
```

The same language scales to data-parallel numeric code—one width-generic
function runs on both a single `u8` and a 4-lane vector:

```vero
import std.simd.Simd

fn dot[const N: int](a: Simd[u8, N], b: Simd[u8, N]) -> i32 {
    return (a.widen.[i32]() * b.widen.[i32]()).reduce_sum()
}

fn main() {
    let scalar = dot(3u8, 4u8)
    let vector = dot(Simd.from([1u8, 2, 3, 4]), Simd.from([10u8, 20, 30, 40]))
    print(scalar, vector)?
}
```

## Quick start

To install from source, use **Rust 1.99+**, Cargo, Python 3.11+ and
[LLVM 23](CONTRIBUTING.md#prerequisites). Put the LLVM tools on
`PATH` or set `LLVM_BIN_DIR` to the LLVM 23 `bin` directory.

```sh
git clone https://github.com/nijaru/vero.git
cd vero
prefix="${CARGO_HOME:-$HOME/.cargo}"
cargo install --locked --path . --root "$prefix"
python3 scripts/build_sysroot.py --out "$prefix/lib/vero"
```

The installed compiler never runs Rust tools. Checking, formatting, LSP
and most inspection need only `vero`. Native builds and `inspect --llvm`
use the prebuilt runtime in `lib/vero` next to `bin`. Native builds also
need LLVM. Set `VERO_SYSROOT` to use a different runtime directory.

Put the compiler on `PATH` and create a package beside the checkout:

```sh
export PATH="$prefix/bin:$PATH"
cd ..
vero init hello
cd hello
vero run
vero test
```

`vero run` prints `Hello, Vero!`. `vero test` runs the greeting test in
`src/main_test.vro`. Next, try the [tour](docs/guide/01-tour.md) or
[build a multi-module package](docs/guide/05-modules-and-projects.md).

[Common commands](docs/spec/09-representation-and-tooling.md#project-and-target-selection):

- `vero check [path]` — check a standalone file or a package module. `vero check --all` includes unimported modules, not test files.
- `vero build [--opt 0|1|2|3]` — build a native executable or library (default `--opt 2`).
- `vero fmt [--check]` — format Vero source files.
- `vero inspect --public` / `--api` — print the selected module's public interface as text or JSON.
- [`vero inspect --mir`, `--llvm` or `--layout`](docs/spec/09-representation-and-tooling.md#inspecting-generated-code-and-layout) — examine generated code or data layout.
- `vero build --timings` — see [compiler time and cache reuse](docs/spec/09-representation-and-tooling.md#compiler-timings) on stderr.
- `vero lsp` — run the language server over stdio ([editor setup](editors/README.md)).

## Platform support

| Target | Status |
| --- | --- |
| Native CPU (macOS arm64, Linux x86-64) | Qualified with LLVM 23 |
| [Freestanding AArch64](docs/spec/09-representation-and-tooling.md#freestanding-aarch64-libraries) | Selected C exports in a static library; [emulated image test](tests/README.md#freestanding-aarch64) |
| Metal (Apple Silicon) | Tested on hardware |
| Vulkan (Linux) | Tested on Mesa Lavapipe (software) and NVIDIA RTX 4090 |
| CUDA (Linux) | Tested on NVIDIA RTX 4090 |

See [GPU qualification](tests/README.md#gpu-qualification) to require a
specific backend in tests and [compute placement](docs/stdlib/compute.md#mapping-to-a-host-result)
to select one at runtime.

## License

Vero is licensed under the [Apache License 2.0](LICENSE).
