# Vero

Vero is an experimental systems and general-purpose programming language.
It combines **mutable value semantics** with **dependent views**: functions can
work directly with a caller’s data without taking ownership of it.

Vero v0.0.1 is unreleased. The language, standard
library, and tools can change. [Install from source](#install-and-run) or
explore [Ledger](examples/ledger/README.md), a multi-module CLI with tests.

A function reads its arguments by default. `mut` grants exclusive access
to change a value in place, and `take` transfers ownership. The compiler
checks that a view never outlives its backing storage, without named
lifetime parameters, garbage collection, or hidden reference counting.

A fallible function returns `T ! E`. Use `?` to propagate an error and
`catch` to handle it locally. Here a parser validates UTF-8 and returns an
optional heading as a view into the caller’s byte list. The caller supplies
a default with `??`.

```vero
fn heading(bytes: Span[u8]) -> Str? ! Utf8Error from bytes {
    let text = Str.try_from_bytes(bytes)?
    if text.is_empty() {
        return None
    }
    Some(text)
}

fn main() {
    let bytes = List[u8].of(86, 101, 114, 111)
    let title = heading(bytes) catch _ => None
    print(title ?? "Untitled")
}
```

Use an `Arena` for scoped bulk reclamation, `Pool[T]` with typed `Id[T]`
handles for individually removable objects, and `Table[T]` when named fields
belong in contiguous columns. Hosted lightweight tasks use `scope` and
`spawn` around ordinary functions. Native CPU code lowers through MLIR;
accelerator kernels compile from the same checked program. The low-level
boundary uses explicit `unsafe` operations and `extern "C"` interfaces.

## Language and compiler

Start with the [language specification](docs/spec/README.md) and
[standard library](docs/stdlib.md). The [documentation map](docs/README.md)
links to complete programs, accept/reject witnesses, and comparative evidence.
See the [roadmap](docs/roadmap.md) for compiler support and open work. The
[KV server](docs/specimens/kv-server/README.md) combines multiple packages,
hosted tasks and channels, and C interop.

## Install and run

Install Rust stable (1.99 or newer) with Cargo and put Cargo’s bin directory
on `PATH`. Checking, formatting, inspection, and test discovery don’t
require LLVM.

For `vero build`, `vero run`, and test execution, keep `rustc` on `PATH`
(or set `RUSTC`) and install all six **LLVM 23** tools: `mlir-opt`,
`mlir-translate`, `llvm-link`, `opt`, `clang`, and `llvm-ar`. Set
`LLVM_BIN_DIR` to their bin directory or put them on `PATH`.

On macOS with Homebrew:

```sh
brew install llvm@23
export LLVM_BIN_DIR="$(brew --prefix llvm@23)/bin"
```

From this checkout:

```sh
cargo install --locked --path .
vero check examples/hello.vro
vero run examples/hello.vro
```

The program prints `Vero`. Try the [single-file examples](examples/README.md)
for more on parsing, ownership, and views.

## Work on a package

`vero init demo` creates a new executable package with a test. For an
existing multi-module package, try [Ledger](examples/ledger/README.md):

```sh
cd examples/ledger
vero check src/store
vero check --all
vero test --list
vero test
vero fmt --check
vero inspect --api src
vero build --opt 0
vero run -- deposit:1250 lunch:-475
```

A target selects a module and its imports. An edit outside that graph can
still give `vero check src/store` a [cache hit](docs/spec/09-representation-and-tooling.md#local-caches).
`--all` also checks unimported modules. `vero test` includes test files;
`--list` only discovers test IDs.
Use `--opt 0` for quicker native builds or omit it for the default `--opt 2`.
Configure your editor to launch `vero lsp` over standard input and output.
See the [Tree-sitter grammar and Zed setup](editors/README.md).

## Platform status for v0.0.1

| Target | Qualification |
| --- | --- |
| Native CPU: macOS arm64, Linux x86-64 | Qualified with LLVM 23. |
| Metal on Apple Silicon | Tested on hardware. |
| Vulkan on Linux | Tested with Lavapipe (software). |
| CUDA and hardware Vulkan | Experimental; not qualified on hardware. |

The [roadmap](docs/roadmap.md#implementation-and-qualification) links to
specific workloads and limits. Other hosts are unverified.
