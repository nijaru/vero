# Kero

Kero is an experimental systems language with braced syntax, affine owned data,
explicit references, borrowed byte views, and typed errors. Its current CPU subset compiles a real
two-module file parser into a native executable. Humans and agents use the same
language.

The compiler is a clean-sheet Rust implementation. Parsing, name resolution,
type/access checking, and native execution share one checked program. There is
no interpreter, legacy dialect, or execution fallback. The language is unstable;
the version remains `0.0.1`, not a release or compatibility milestone.

## Build and run

Install Rust 1.91 or newer with Cargo, and LLVM 23 with MLIR tools. Native
output uses MLIR/LLVM and a standalone Unix runtime compiled with Rust; it
requires no Mojo installation. Qualified native routes are macOS arm64 and
Debian 13 Linux arm64. See [verification](docs/conformance.md) for toolchain
versions and the translated x86-64 runner's limitations.

On macOS with Homebrew:

```sh
brew install llvm@23
export LLVM_BIN_DIR="$(brew --prefix llvm@23)/bin"
```

Elsewhere, select the LLVM 23 tool directory with `LLVM_BIN_DIR`, or put it
on `PATH`. See [backend requirements](docs/backend.md).

```sh
cargo build --locked
cargo run -- check examples/records/main.kero
cargo run -- build examples/records/main.kero -o target/records
target/records examples/records/input.txt
cargo run -- run examples/records/main.kero -- examples/records/input.txt
```

The parser retains owned input and record offsets, then prints borrowed keys:

```text
3
name
mode
limit
```

Input uses `key=value\n` records. Reads are bounded to 1 MiB; malformed data
returns a typed parse error with a byte offset. See [the workload](examples/README.md).

`check SOURCE` checks a source graph without invoking the native toolchain.
`build SOURCE [-o PATH]` installs a native binary, defaulting to `a.out`.
`run SOURCE -- ARGUMENTS` builds and executes natively, forwarding program
arguments and exit status. Failed checks or native builds preserve an existing
output. Set `RUSTC` to select the runtime compiler executable.

## Supported scope

The subset includes ordinary functions, relative file imports, records and
payload variants, exhaustive matches, `while`, owned `Bytes` and `List[T]`,
read-only `View`, shared/exclusive references to borrow-free types, function
origin contracts and borrowed returns, checked `I64` arithmetic, and
`Result[T, E]` with `?`. Records and enums declare origin parameters; nominal
values, Lists, and Results retain shared-borrow components.
Existing affine owners transfer with `move`; `move mut` gives the taken
parameter writable storage. Read and mutable parameters borrow. Normal exits
clean up lexical owners; traps have no cleanup guarantee.

Exclusive aggregate components, references to borrow-containing storage,
replacing borrowed exclusive descriptor slots, partial moves, recursive types,
user generics,
closures, floating point, FFI, concurrency, hardware, and freestanding
execution are unsupported. Unknown names and operations are rejected.
Linux qualification uses containers, not bare-metal Fedora. Other targets remain
unqualified, and the embedded runtime does not support Windows.

## Development

```sh
cargo fmt --all -- --check
rustfmt --edition=2024 --check src/runtime.rs
cargo test --locked --workspace
cargo test --locked --workspace --release
cargo clippy --locked --workspace --all-targets -- -D warnings
clippy-driver --edition=2024 --test --emit=metadata src/runtime.rs -o /tmp/kero-runtime.rmeta -D warnings
```

- [Language subset](docs/language.md)
- [Design direction](docs/constitution.md), [next-core contract](docs/core-design.md),
  and [roadmap](docs/roadmap.md)
- [Compiler boundary](docs/compiler-semantics.md) and [native backend](docs/backend.md)
- [Verification and limitations](docs/conformance.md)

The old compiler, corpus, and build environment were replaced, not maintained
as another supported language. Historical experiments remain in Git.
