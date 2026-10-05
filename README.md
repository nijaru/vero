# Kero

Kero is an experimental systems language with braced syntax, affine owned data,
borrowed byte views, and typed errors. Its current CPU subset compiles a real
two-module file parser into a native executable. Humans and agents use the same
language.

The compiler is a clean-sheet Rust implementation. Parsing, name resolution,
type/access checking, and native execution share one checked program. There is
no interpreter, legacy dialect, or execution fallback. The language is unstable;
the version remains `0.0.1`, not a release or compatibility milestone.

## Build and run

Install a Rust toolchain with Cargo and the host's native linker. The manifest
requires Rust 1.91 or newer; the exercised environment is macOS arm64 with
Rust 1.91 and 1.99. Native output currently uses `rustc` and a Unix runtime.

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
output. Set `RUSTC` to select the native compiler executable.

## Supported scope

The subset includes ordinary functions, relative file imports, records and
payload variants, exhaustive matches, `while`, owned `Bytes` and `List[T]`,
read-only `View`, checked `I64` arithmetic, and `Result[T, E]` with `?`.
Existing affine owners transfer with `move`; read and mutable parameters
borrow. Normal exits clean up lexical owners; traps have no cleanup guarantee.

Borrowed returns/fields, partial moves, recursive types, user generics,
closures, floating point, FFI, concurrency, hardware, and freestanding
execution are unsupported. Unknown names and operations are rejected.
Only the local macOS arm64 native route has been exercised; Linux is not yet
qualified, and the embedded runtime does not support Windows.

## Development

```sh
cargo fmt --all -- --check
cargo test --locked --workspace
cargo test --locked --workspace --release
cargo clippy --locked --workspace --all-targets -- -D warnings
```

- [Language subset](docs/language.md)
- [Design direction](docs/constitution.md) and [roadmap](docs/roadmap.md)
- [Compiler boundary](docs/compiler-semantics.md) and [native backend](docs/backend.md)
- [Verification and limitations](docs/conformance.md)

The old compiler, corpus, and build environment were replaced, not maintained
as another supported language. Historical experiments remain in Git.
