# Vero

Vero is an experimental general-purpose language. The [language redesign](docs/design/README.md)
starts from a simple goal: the complexity a programmer encounters should
be proportional to the complexity of the problem. Design 10 is the implementation target.
The examples and commands below use the current compiler.

In today's Vero, a function can lend
part of its input to the caller without copying the data or taking ownership.
The compiler checks that the backing storage stays valid. Vero needs no
named lifetime parameters, garbage collector or implicit reference counting.

In [hello.vro](examples/hello.vro), `heading` validates UTF-8 and returns
a `Str` view, or `None` for empty input. `from bytes` tells the caller
which input can back that view.

```vero
fn heading(bytes: Span[u8]) -> Str? ! Utf8Error from bytes {
    let text = Str.try_from_bytes(bytes)?
    if text.is_empty() {
        return None
    }
    Some(text)
}

fn main() {
    let title = heading(b"Vero") catch _ => None
    print(title ?? "Untitled")
}
```

`T ! E` means success with a `T` or failure with an `E`. The `?` after
`try_from_bytes` propagates a validation error. Here `catch` treats invalid
input like empty input, so `??` supplies the same default in both cases.

Vero v0.0.1 is unreleased. Until the first release, the language, library
and tools can change without [backward compatibility](docs/roadmap.md#compatibility).

## Install and run

You can check your first program without LLVM. Install Rust 1.99 or newer
and Cargo, and put Cargo’s `bin` directory on `PATH`.

```sh
git clone https://github.com/nijaru/vero.git
cd vero
cargo install --locked --path .
vero check examples/hello.vro
```

`vero check` exits silently on success. Formatting, inspection and test
discovery also work without LLVM.

For native builds, runs and tests, keep `rustc` on `PATH` (or set `RUSTC`).
Use an **LLVM 23** installation that includes MLIR: `mlir-translate`,
`llvm-link`, `opt`, `clang` and `llvm-ar`. Put its `bin` directory on `PATH`
or set `LLVM_BIN_DIR` to that directory. An explicit setting takes
precedence and disables fallback. Otherwise, after trying `PATH`, Vero
checks Homebrew on Apple Silicon or the LLVM 23 directories on Linux.

On macOS with Homebrew:

```sh
brew install llvm@23
```

On Gentoo with LLVM and Clang 23, add `llvm-core/mlir:23`. On Debian
with the LLVM 23 repository, install `mlir-23-tools` alongside Clang
and LLVM. The [test guide](tests/README.md#verify-a-checkout) covers
native and container runs.

Run the example from the repository root:

```sh
vero run examples/hello.vro
```

This prints `Vero`. Continue with [Learn Vero](docs/guide/README.md), six
short chapters from parsing a reading to testing a package and sending
batches between tasks. For standalone programs, browse the
[single-file examples](examples/README.md).

## Work on a package

`vero init demo` creates an executable package with a test. To try an
existing package, run these commands from the repository root:

```sh
cd examples/ledger
vero check src/store
vero check --all
vero test --list
vero test
vero fmt --check
vero inspect --public src
vero build --opt 0
vero run -- deposit:1250 lunch:-475
```

[Ledger](examples/ledger/README.md) validates both postings before printing
them and reports a balance of `775 cents`. Follow a posting across modules
to see Vero’s **mutable value semantics**: parameters read by default,
`mut` grants exclusive access and `take` transfers ownership. `entries()`
lends a **dependent view** of the ledger. The compiler rejects another
posting if the caller still needs that view.

- `check src/store` checks the store and its imports. `--all` also checks
  unimported modules. `test` includes test files; `--list` only discovers tests.
- `vero fmt` rewrites source files. `vero fmt --check` reports drift without writing.
- `inspect --public src` shows the package’s public interface as readable text;
  `inspect --api src` emits the same public interface as versioned JSON for tools.
- `build --opt 0` skips most native optimizations; the default is `--opt 2`.

For a larger CLI, [Logscope](examples/logscope/README.md) parses log files
concurrently, aggregates requests by service and writes a table or JSON.

For completion, navigation and rename, launch `vero lsp` over standard
input and output. Use the [Zed extension](editors/zed-vero/README.md) or,
in VS Code, a language client that can launch a custom server over stdio.
See the [editor guide](editors/README.md) for setup and grammar details.

## Platform status for v0.0.1

| Target | Qualification |
| --- | --- |
| Native CPU: macOS arm64, Linux x86-64 | Qualified with LLVM 23. |
| Metal on Apple Silicon | Tested on hardware. |
| Vulkan on Linux | Tested with Lavapipe (software). |
| CUDA and hardware Vulkan | Experimental; not qualified on hardware. |

Other hosts are unverified. The [roadmap](docs/roadmap.md#implementation-and-qualification)
links to the tests and explains their limits.

## Explore the language

- [Language specification](docs/spec/README.md) and [standard library](docs/stdlib.md):
  ownership, typed errors, layout and the cost of library operations.
- [KV server](docs/specimens/kv-server/README.md): scoped tasks, bounded
  channels and a safe wrapper around a C library.
- [Physics table](docs/specimens/physics-table/README.md): columnar storage
  and a computation shared by CPU and GPU.
- [Documentation map](docs/README.md): design principles, complete programs
  and small edits that change what the checker accepts.

## Working on the compiler

Run `python3 scripts/verify.py --quick` from the repository root for lint,
formatting, documentation links and frontend tests. This needs Rust with
Clippy and rustfmt, but no LLVM. See the [test guide](tests/README.md) for
native tests, GPU requirements and how to run a single suite.
