# Backend and development environment

## Prototype implementation

The current compiler is written in Mojo. `pixi.lock` pins the development
environment; `mojoproject.toml` defines build and verification tasks. This is
a prototype implementation choice, not a requirement that Kero participate in
Mojo's ecosystem.

`pixi run build` compiles `src/main.mojo` into `.kero-build/kero`.
The source interpreter, general KIR interpreter, and native adapter have
different coverage and do not share one frontend-produced checked program.
See [compiler-semantics.md](compiler-semantics.md).

`tools/direct_mlir.sh` invokes the bounded MLIR adapter, then `mlir-opt`,
`mlir-translate`, and Clang to produce and execute a CPU binary.
MLIR/LLVM output is useful lowering evidence; it is not proof of support for
the whole parsed language.

## Build target contract

The declared prototype native target is `[build].target` in `kero.toml`:
`arm64-apple-macosx`. The direct-MLIR tool accepts an explicit
`KERO_TARGET` override. A target is a build input, not an ambient host fact.
Using an override does not qualify that target.

The development environment includes macOS arm64 and Linux x86-64 packages.
Only the exercised target/backend combination should be claimed as supported.
No GPU, WebAssembly, Windows, or freestanding qualification follows from
LLVM's target list.

On macOS, the pinned linker must understand the selected SDK. If a newer
Xcode SDK causes `libSystem.tbd` architecture errors, set `SDKROOT` to an
installed compatible SDK for the command. See the [README](../README.md).
This changes the build environment, not language semantics.

## Revised implementation choices

The next implementation should select its host and native output path based on
a general frontend's needs and integration cost. Rust with LLVM is a credible
clean-sheet route; C++ may suit direct MLIR integration. Existing Mojo components
may be reused where they are actually cheaper and fit the checked boundary.

Do not maintain competing interpreters, source-shaped native emitters, and
bootstrap compiler paths merely to demonstrate independence. C emission is
also a legitimate bounded implementation choice; it is not a second language
semantics. A backend must preserve checked numeric/resource contracts or reject
the operation.

Foreign ABI support, native code generation, and device compilation are
different contracts. Choosing LLVM or MLIR does not provide automatic Mojo,
C++, Python, or GPU interoperability. Qualify each boundary with real ownership
and failure behavior when its workload is active.
