# Vero

Vero is an experimental systems and general-purpose language for humans and
agents. Clean-Slate Vero brings **Mutable Value Semantics and Dependent Views**
to everyday code, with the same ownership rules for CPU and accelerator work.

Reading a value borrows it. `mut` gives a function exclusive access to change
its caller’s data in place, and `take` transfers ownership. Views use ordinary
field and index syntax. The checker tracks their backing storage, with zero
`'a` lifetime annotations. The design uses zero garbage collection and zero
hidden reference counting.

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
    print_or_exit(title ?? "Untitled")
}
```

Use an `Arena` for scoped bulk reclamation, `Pool[T]` with typed `Id[T]`
handles for individually removable objects, and `Table[T]` when named fields
belong in contiguous columns. Hosted lightweight tasks use `scope` and
`spawn` around ordinary functions. The design calls for direct MLIR lowering
for CPU and GPU code, with explicit `unsafe` operations and `extern "C"`
interfaces at the low-level boundary.

## Clean-Slate design

The example above illustrates the selected design. Start with the
[language specification](docs/spec/README.md) and
[standard library](docs/stdlib.md). The [documentation map](docs/README.md)
links to full programs, accept/reject witnesses, and comparative evidence.
The [language design and all four cross-module soundness gates](docs/roadmap.md#language-design-review)
are signed off. The project is moving into
[Clean-Slate compiler and tooling architecture and implementation](docs/roadmap.md#clean-slate-vero-implementation-and-qualification).
The [KV server](docs/specimens/kv-server/README.md) brings together multiple
packages, hosted tasks and channels, and C interop in one design specimen.

## Install and run

**Paused V1 prototype.** The commands below run the existing compiler and its
examples. See the [implemented subset](docs/language.md) for accepted source
and [conformance](docs/conformance.md) for recorded checkpoints. These runs
provide execution evidence for V1 only. Clean-Slate qualification is ahead.

Install from the repository root with the Rust toolchain selected by the
checkout. Checking and formatting need no LLVM tools. Building and running
programs require LLVM 23 with MLIR tools. See the [backend guide](docs/backend.md).

On macOS with Homebrew:

```sh
brew install llvm@23
export LLVM_BIN_DIR="$(brew --prefix llvm@23)/bin"
```

On other hosts, put the LLVM tool directory on `PATH` or set `LLVM_BIN_DIR`.
Ensure Cargo’s bin directory is on `PATH`.

```sh
cargo install --locked --path .
vero check examples/basics/hello.vro
vero run examples/basics/hello.vro
```

The program prints `Hello, Vero!`. For more runnable V1 programs, see the
[ownership walkthrough](docs/learn.md) and [example guide](examples/README.md).
