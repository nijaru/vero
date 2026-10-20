# Vero

Vero is an experimental native systems language for humans and agents, with checked
ownership/borrowing, typed errors, and predictable resource use. Its Rust compiler
checks a program before lowering through MLIR/LLVM to a native executable. The language
and APIs are unstable.

**Migration boundary:** the accepted design is now an affine value language with
explicit references and modular interfaces. The compiler is partway through that
breaking migration. [Core design](docs/core-design.md) owns the new contract;
[language reference](docs/language.md) owns what actually works. The commands and
example source below target the current compiler, not an unimplemented design example.

## Build and run

Use the latest stable Rust and LLVM 23 with MLIR tools. Run rustup update stable before
qualification; older Rust compatibility is not maintained. Native execution supports
64-bit Unix hosts. [Conformance](docs/conformance.md#platform-evidence) records exact
qualified source/routes and gaps; a documentation revision is not a native checkpoint.

On macOS with Homebrew:

```sh
brew install llvm@23
export LLVM_BIN_DIR="$(brew --prefix llvm@23)/bin"
```

Elsewhere set LLVM_BIN_DIR to the LLVM 23 tool directory or place it on PATH. See
[backend requirements](docs/backend.md) for required tools.

```sh
cargo build --locked
cargo run --locked -- check examples/basics/hello.vro
cargo run --locked -- run examples/basics/hello.vro
```

This prints `Hello, Vero!` followed by LF. The [example guide](examples/README.md#start-small)
adds functions, loops, collections, borrowing and typed errors. For a file parser:

```sh
cargo run --locked -- check examples/records/main.vro
cargo run --locked -- build examples/records/main.vro -o target/records
target/records examples/records/input.txt
cargo run --locked -- run examples/records/main.vro -- examples/records/input.txt
```

The parser retains owned input plus record offsets and prints:

```text
3
name
mode
limit
```

Reads are bounded to 1 MiB. Malformed input reports a typed parse error with a byte
offset. Current collection counts, offsets, argument indexes, and read limits use U64;
Usize belongs to the pending redesign. print_u64/print_i64 print decimal plus LF and
flush on success; errors can follow partial output. [The example guide](examples/README.md)
owns the format, query behavior, and statuses.

The [ownership walkthrough](docs/learn.md) explains values, borrowing, and cleanup
with a small runnable program. [Documentation](docs/README.md) separates learning,
current reference rules, accepted design, and implementation details.

## CLI

- check SOURCE checks the source graph without native tools; library roots need no main.
- fmt SOURCE formats one parsed file; --check verifies layout and --write replaces
  after successful parsing/staging. Formatting does not load imports.
- build SOURCE [-o PATH] installs a native binary, default a.out.
- run SOURCE -- ARGUMENTS builds/runs and forwards arguments and exit status.

Failed checks/builds preserve an existing output. RUSTC selects the compiler used for
the standalone runtime. The [backend](docs/backend.md) documents installation and
internal boundaries; neither its Rust objects nor its ABI are language guarantees.

## Design and development

[Documentation index](docs/README.md) separates accepted design, implemented behavior,
architecture, and qualification. The [roadmap](docs/roadmap.md) orders the breaking
migration; [design witnesses](docs/design-witnesses.md) specify important composition
outcomes, not delivered support or a soundness proof. CPU-first remains the records
parser/query with bounded generic, lending, and resource witnesses.

Run [required verification](docs/conformance.md#required-commands), including debug/
release and separate standalone runtime checks, for affected compiler changes. Do not
advance capability or platform claims merely by adopting a design. No compatibility,
release, public ABI, performance, or stability promise is made.
