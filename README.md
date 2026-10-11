# Vero

Vero is an experimental systems language with affine owned data, explicit
references, borrowed byte views, and typed errors. Its Rust compiler checks a
program before lowering it through MLIR/LLVM to a native executable.
The language and its APIs are unstable.

## Build and run

Use the latest stable Rust toolchain with Cargo, and LLVM 23 with MLIR tools.
Run `rustup update stable` before building; the repository selects `stable`.
Older Rust compatibility is not maintained. Native
execution currently supports 64-bit Unix hosts. Native qualification covers
macOS arm64 and Debian 13 Linux arm64/x86-64, with feature-specific checkpoints. See [verification](docs/conformance.md) for platform evidence and gaps.

On macOS with Homebrew:

```sh
brew install llvm@23
export LLVM_BIN_DIR="$(brew --prefix llvm@23)/bin"
```

Elsewhere, set `LLVM_BIN_DIR` to the LLVM 23 tool directory, or put it on
`PATH`. See [backend requirements](docs/backend.md) for the required tools.

Build and run the two-module record parser:

```sh
cargo build --locked
cargo run --locked -- check examples/records/main.vro
cargo run --locked -- build examples/records/main.vro -o target/records
target/records examples/records/input.txt
cargo run --locked -- run examples/records/main.vro -- examples/records/input.txt
```

It reads `key=value\n` records, retains the owned input and record offsets,
and prints borrowed keys:

```text
3
name
mode
limit
```

Reads are bounded to 1 MiB. Malformed data returns a typed parse error with a
byte offset. Argument indexes and file limits use U64, as do collection lengths
and offsets. The example prints counts and offsets with `print_u64`; `print_i64`
is available for signed values. Both print exact decimal plus LF and flush.
See [the example](examples/README.md) for its format and behavior.

## CLI

- `check SOURCE` checks the source graph without invoking the native toolchain.
- `fmt SOURCE` prints formatted source; `--check` checks layout and `--write`
  replaces that file after successful parsing. Formatting does not load imports.
- `build SOURCE [-o PATH]` installs a native binary, defaulting to `a.out`.
- `run SOURCE -- ARGUMENTS` builds and executes the program, forwarding its
  arguments and exit status.

Failed checks or builds preserve an existing output. `RUSTC` selects the Rust
compiler used to build the standalone runtime.

## Language scope

The implemented subset has functions and inherent methods, relative file imports,
records and enums, exhaustive matches, targeted loops, all eight fixed-width
integers, IEEE F32/F64, and `Result[T, E]` with `?`. `Bytes` and `List[T]` own storage. Views and references borrow it; records,
enums, and containers can retain shared borrowed components with checked origin
contracts. Ownership-receiving contexts transfer affine owners automatically;
optional `move` makes acquisition explicit, and `move mut` parameters receive
writable owned storage. Normal exits clean up lexical owners.
The embedded `std.text` library provides owning UTF-8 Text, zero-copy byte
conversion, borrowed views, and explicit copying and appending.

Exclusive descriptors in finite records, enums, and Results support relocation,
access through references, borrowed slot rebinding, and checked parent/child transport.
Initialized `replace`/`swap`, origin-parameterized methods, and custom Drop for
finite owned borrowed schemas are supported, including conditional payload cleanup.
Application entry errors may use closed value types. Transparent generic aliases
and finite parameterized records/enums support local type-argument inference
and checked Copy requirements. Branching supports `else if` and explicit final
catchall arms; matches without a catchall remain exhaustive by named variant.
Arbitrary partial moves, exclusive collection elements, recursive borrowed data,
generic executable bodies, parameterized implementations, recursively
parameterized data, general traits, closures,
FFI, concurrency, hardware access, and freestanding execution are not implemented. The hosted runtime does not support Windows or 32-bit targets.

See the [language reference](docs/language.md) for syntax, builtins, ownership,
and current restrictions. The [core design](docs/core-design.md) specifies the
accepted language beyond this subset; it is not a claim of implementation.

## Development

Run the [verification commands](docs/conformance.md#required-commands), including
debug and release tests and the standalone runtime checks. Native tests need the
same LLVM tools as native builds.

- [Documentation index](docs/README.md)
- [Purpose and design constraints](docs/constitution.md)
- [Roadmap](docs/roadmap.md)
- [Compiler architecture](docs/compiler-semantics.md) and [native backend](docs/backend.md)
