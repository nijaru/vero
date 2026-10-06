# Native backend

## One checked input

`src/backend.rs` emits Rust from the opaque `CheckedProgram`; it cannot
parse source or resolve names independently. Function IDs, field/variant IDs,
types, parameter modes, lexical blocks, source spans, and explicit affine
extraction come from the checker. The emitted runtime is
`src/native_runtime.rs`.

Rust emission is the initial native route, not a Rust interoperability promise.
MLIR is the preferred planned replacement, with LLVM native lowering as needed;
using either does not require Mojo integration. A complete migration must retain
source checking, defined numerics, ownership/cleanup, and real workload behavior.
The hosted runtime's ABI/layout boundary must be explicit rather than inherited
accidentally from Rust values.

There is no interpreter or backend selector. A native-toolchain failure is an
error, never permission to execute a different program.

## Building and installing

`build SOURCE [-o PATH]` checks the complete source graph, emits into a private
staging directory in the output parent, and invokes `RUSTC` (default
`rustc`) with Rust edition 2024, optimization level 2, and panic abort.
After successful compilation it atomically renames the staged executable to
the requested path. Checking, invocation, compiler, or installation errors
do not replace an existing artifact. Output paths cannot overwrite loaded
source files. Scratch removal is best-effort.

`run SOURCE -- ARGUMENTS` uses the same build route with a temporary executable,
forwards OS-string arguments, and propagates its integer exit status.
Signal termination maps to CLI status 1. There is no persistent cache or
public artifact wire format.

The source checker does not invoke the backend or execute package/build code.
Selecting an external native compiler is a trusted build-environment choice.

## Runtime contract

- `I64` arithmetic is checked even under optimization. Invalid arithmetic,
  indices, slice bounds, byte values, and entry status trap with status 70.
- Calls and operands evaluate left-to-right; Boolean operators short-circuit.
  Record initializers evaluate in written order.
- Owners use lexical native RAII. Normal returns and `?` clean up initialized
  owners; transfers do not clone. Borrow end points do not determine destruction.
- Traps, panic/allocator abort, and process termination have no cleanup guarantee.
  Allocation failure is not currently a typed Kero error.
- File reads are bounded, detecting a byte beyond the limit. Arguments and
  paths preserve Unix bytes; byte data is not implicitly decoded as text.
- Output is unbuffered through a temporary owned duplicate of stdout, so Unix
  write failures are not suppressed by the host's global stdout wrapper. Writes
  and flushes return typed `IoError`; flushing is not disk synchronization.
  Destruction is not a successful flush, commit, or other fallible finalization.
- `main` returns `I64` in 0–255, or `Result[I64, IoError]`.
  An entry error prints its variant to stderr and exits 1.

The generated code uses safe Rust and private runtime types, not a public ABI.
Rust checking is useful implementation defense, not a substitute for Kero
access/type checking or a proof of the full language.

## Targets

The current build uses the native compiler's host target. No cross-target flag,
layout contract, FFI, freestanding route, or device runtime is exposed.
The embedded runtime uses Unix argument/path APIs. macOS arm64 is exercised;
Linux remains unqualified and Windows native output is unsupported.

A second target or backend must preserve the checked language contracts and
qualify actual resource and failure behavior. A compiler's target list alone
does not establish Kero support.
