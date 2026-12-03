# Vero

Vero is an experimental general-purpose programming language for humans and agents.
It aims to combine expressive, readable code with native performance, correctness,
and safety. High-level abstractions and low-level control belong in the same
language. The [constitution](docs/constitution.md) explains the design priorities.

**Design and prototype:** the accepted language uses affine values, explicit
references, and modular interfaces. Its Rust compiler checks a program before
lowering through MLIR/LLVM, but has not completed the migration to that design.
[Core design](docs/core-design.md) owns intended syntax and semantics;
[language reference](docs/language.md) owns what actually works. The commands and
example source below target the current compiler. The language and APIs are unstable.

## Install and run

Use the latest stable Rust. Checking and formatting do not need LLVM; building,
running, and testing Vero programs also require LLVM 23 with MLIR tools. See the
[macOS and Linux checkpoints](docs/conformance.md#platform-evidence) for the hosts
and toolchain versions actually tested.

On macOS with Homebrew:

```sh
brew install llvm@23
export LLVM_BIN_DIR="$(brew --prefix llvm@23)/bin"
```

Elsewhere set LLVM_BIN_DIR to the LLVM 23 tool directory or place it on PATH. See
[backend requirements](docs/backend.md) for required tools.

From the compiler checkout, install `vero` (ensure Cargo's bin directory is on
`PATH`):

```sh
cargo install --locked --path .
vero check examples/basics/hello.vro
vero run examples/basics/hello.vro
```

This prints `Hello, Vero!` followed by LF. The [example guide](examples/README.md#start-small)
adds functions, loops, collections, borrowing and typed errors. For a file parser:

```sh
cargo run --locked -- check examples/records/list
cargo run --locked -- build examples/records/list -o target/records
target/records examples/records/input.txt
cargo run --locked -- run examples/records/list -- examples/records/input.txt
```

The parser retains owned input plus record offsets and prints:

```text
3
name
mode
limit
```

Reads are bounded to 1 MiB. Malformed input reports a typed parse error with a byte
offset. Collection counts, offsets, argument indexes, and read limits use native int.
print_int and the fixed-width print_u64/print_i64 printers emit decimal plus LF
and flush on success; errors can follow partial output.
[The example guide](examples/README.md) owns the format, query behavior, and statuses.

The [ownership walkthrough](docs/learn.md) explains values, borrowing, and cleanup
with a small runnable program. [Documentation](docs/README.md) separates learning,
current reference rules, accepted design, and implementation details.

## Work outside the compiler checkout

Copy the [room reservations project](examples/README.md#room-reservations) to a
new directory. It includes its local library and a test of the public API:

```sh
cp -R examples/reservations ../vero-reservations
cd ../vero-reservations
vero check --list-sources
vero test
mkdir -p out
vero build -o out/reservations
./out/reservations
```

The manifest supplies the default application and test modules. After building,
you can move the executable and run it without the Vero compiler, project source,
Rust, or LLVM. It still needs a compatible host OS, architecture, and system
libraries; this is not a cross-compilation or portable binary packaging workflow.

## CLI

- check SOURCE checks the source graph without native tools; library roots need no main.
- fmt SOURCE formats a file, or walks a directory with --check or --write.
  --check reports files that need formatting; --write replaces changed files
  after successful parsing. Formatting does not load imports.
- build SOURCE [-o PATH] installs a native binary, default a.out.
- run SOURCE -- ARGUMENTS builds/runs and forwards arguments and exit status.
- inspect SOURCE shows the checked public interface; use `--decl NAME` for
  a declaration or `--at LINE:COLUMN` on a file for a checked expression.
- test runs the executable test modules declared by the project. Use
  `vero test --keep-going` to run all modules and see pass/fail totals, or
  `vero test --filter parser` to rerun modules with `parser` in their declared path.
  Add `--list` to preview those paths without compiling or running them.

Failed checks/builds preserve an existing output. RUSTC selects the compiler used for
the standalone runtime. The [backend](docs/backend.md) documents installation and
internal boundaries; neither its Rust objects nor its ABI are language guarantees.

## Design and development

[Documentation index](docs/README.md) separates accepted design, implemented behavior,
architecture, and qualification. The [roadmap](docs/roadmap.md) orders the breaking
migration; [design witnesses](docs/design-witnesses.md) specify important composition
outcomes, not delivered support or a soundness proof. The runnable CPU examples
include [records and reports](examples/README.md#utf-8-records-and-numeric-report)
and a [streaming P5 inspector](examples/pgm-inspect/README.md#read-p5-in-chunks).
The [CPU/GPU compute specimen](docs/specimens/parallel-compute/README.md) describes
a separate design target, not a runnable GPU workflow. Design feedback
is most useful with a complete program, a realistic refactor, or a measured cost that
exposes a trade-off. Neither the accepted design nor the current compiler establishes
that Vero is optimal or superior to other languages.

Run [required verification](docs/conformance.md#required-commands), including debug/
release and separate standalone runtime checks, for affected compiler changes. Do not
advance capability or platform claims merely by adopting a design. No compatibility,
release, public ABI, performance, or stability promise is made.
