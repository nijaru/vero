# Vero

Vero is an experimental general-purpose programming language for humans and
agents. It brings affine ownership, explicit reference types, and typed
failure to ordinary application code as well as code that needs direct control
over storage and execution.

**V2 is in design.** The [language specification](docs/spec/README.md) and
[standard library reference](docs/stdlib.md) define the selected contracts.
The [whole-program specimens](docs/README.md#contract-topics-and-combined-programs)
exercise those contracts across module boundaries, recovery, and cleanup.
The [roadmap](docs/roadmap.md) describes open design evaluations and the
future implementation sequence.

**The V1 prototype is runnable.** Compiler implementation is paused while V2
design finalizes. The [implemented subset](docs/language.md) describes the
source accepted by the prototype, and [conformance](docs/conformance.md)
records specific execution checkpoints. The language and APIs are unstable.

## Install and run

From the repository root, install the prototype with the Rust toolchain
selected by the checkout. Checking and formatting need no LLVM tools.
Building and running Vero programs require LLVM 23 with MLIR tools. See the
[backend guide](docs/backend.md) for the required binaries.

On macOS with Homebrew:

```sh
brew install llvm@23
export LLVM_BIN_DIR="$(brew --prefix llvm@23)/bin"
```

On other hosts, put the LLVM tool directory on `PATH` or point
`LLVM_BIN_DIR` to it. Ensure Cargo's bin directory is on `PATH`.

```sh
cargo install --locked --path .
vero check examples/basics/hello.vro
vero run examples/basics/hello.vro
```

The program prints `Hello, Vero!` followed by a newline. Try the
[ownership walkthrough](docs/learn.md) for a small borrowing example, or the
[example guide](examples/README.md) for runnable parsers, reports, and recovery
cases. To run the records example with its supplied input:

```sh
vero run examples/records/list -- examples/records/input.txt
```

For a standalone project layout, see the runnable
[room reservations example](examples/README.md#room-reservations).

## Design and development

The [documentation map](docs/README.md) routes readers to the
[constitution](docs/constitution.md), the design contracts,
[edge-case witnesses](docs/design-witnesses.md), comparative evidence, and
the V1 implementation documents. Design feedback is most useful when a
complete program or realistic refactor exposes a trade-off. For compiler
changes, see the [required checks](docs/conformance.md#required-commands).
