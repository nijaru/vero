# Vero

Vero is an experimental systems and general-purpose programming language.
It combines **mutable value semantics** with **dependent views**: functions can
work directly with a caller’s data without taking ownership of it.

Vero is unreleased. The language, standard library, and tools can change.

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

Install the Vero compiler from the repository root with the Rust
toolchain selected by the checkout. Checking and formatting need no LLVM
tools. Building and running native programs require LLVM 23 with `mlir-opt`,
`mlir-translate`, and `clang`.

On macOS with Homebrew:

```sh
brew install llvm@23
export LLVM_BIN_DIR="$(brew --prefix llvm@23)/bin"
```

On other hosts, put the LLVM tool directory on `PATH` or set `LLVM_BIN_DIR`.
Ensure Cargo’s bin directory is on `PATH`.

```sh
cargo install --locked --path .
vero check examples/hello.vro
vero run examples/hello.vro
```

The program above prints `Vero`. Try the [runnable examples](examples/README.md)
for more on parsing, ownership, and views. For syntax highlighting, see the
[Tree-sitter grammar and Zed setup](editors/README.md).
