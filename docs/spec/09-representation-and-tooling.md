# 9. Representation and Tooling

## One authoritative checked program

One checker resolves names, types, and calls, then tracks initialized
places, active access, view dependencies, and cleanup together. The
checked program records ownership acquisition, capture intents,
disjointness, result dependencies, task and launch obligations, and
target capabilities. Separate compilation exports the public facts
callers can use without exposing private bodies.

CPU, GPU, and tensor lowering consume this checked program directly
through MLIR, with LLVM lowering where appropriate for the target.
Generic instantiation substitutes types and constants and applies
already-checked refinements. Lowering never rescans source to recover
meaning or rechecks a specialized body. It preserves evaluation order,
moves, typed failures, cleanup, and declared numerical policy.

## Operational aliasing and optimization boundaries

An exclusive `mut` access excludes overlapping access outside its
checked loan tree. The checker can use that fact to mark the precise
place and duration for which a backend `noalias` claim holds. A field,
region, or split span grants authority only over its proven footprint.
Copies of views preserve dependencies, and synchronized or foreign
access needs its own facts. Optimization must respect these limits.

Mutable value semantics permit copy elision and scalar replacement
when they preserve observable identity and destruction. Checked
disjointness can justify structure-of-arrays layout for unexposed
storage, SIMD vectorization, or parallel partitioning. Static `Each`
chains inline through the producer's loop. GPU and tensor lowering
honor explicit in-place APIs without hidden bufferization copies.
This guarantee covers storage passed for in-place update. Separate
scratch and data transfers must follow the operation's declared
storage and placement contract.

## Unsafe operations

`unsafe { ... }` permits unsafe operations within its lexical boundary.
Calls through `unsafe fn(Args) -> R` or `extern "C" fn(Args) -> R` require
this block under the [callable type rules](06-callables-and-erasure.md#function-pointers).
An `unsafe fn` publishes caller obligations and uses an unsafe block
where it exercises those obligations. Both forms keep ordinary type,
initialization, access, dependency, and cleanup checking active.
A safe wrapper must establish the contract of every unsafe operation
it invokes.

`Ptr[T]` and `MutPtr[T]` from [`std.mem` or `std.ffi`](../stdlib.md#stdffi)
carry storable raw addresses. They confer no bounds, validity, or
exclusive access. The caller of a raw operation establishes provenance,
range, alignment, initialization state, and
compatible aliasing for the entire access. A read of initialized
storage requires a valid representation of `T`, including its
discriminant, active payload, and scalar validity constraints.

| Unsafe operation | Ownership and initialization |
|---|---|
| `Ptr[T].read_copy(self) -> T` | Requires `T: Copy` and an initialized source. Leaves the source initialized. Also available on `MutPtr[T]`. |
| `MutPtr[T].read_move(self) -> T` | Transfers the initialized owner. The caller vouches that the source is now uninitialized, including any separate cleanup bookkeeping, and prevents further reads or destruction until reinitialized. |
| `MutPtr[T].write_init(self, take v: T) -> void` | Requires an uninitialized destination. Transfers `v` into the slot and makes it initialized. |
| `MutPtr[T].write_replace(self, take v: T) -> T` | Requires an initialized destination. Installs `v` and returns ownership of the old value. Discarding the returned owner destroys it normally. |

The [raw span constructors](../stdlib.md#raw-span-access) take `owner: Owner`
for `Span.from_raw_parts` and `mut owner: Owner` for `MutSpan.from_raw_parts`.
The owner supplies the checked shared or exclusive backing loan, respectively.
Both results are `from owner`. A safe wrapper returning `Span[T] from self`
establishes that dependency with `Span.from_raw_parts(self, ...)`.
Returning a view of a callee-local owner rejects under
[ordinary escape checking](02-ownership-and-borrowing.md#dependent-views).

`len` counts elements and must be nonnegative.
A null pointer is permitted only for an empty view. For a nonempty view,
the pointer must be aligned for `T` and the range must lie within one
live allocation backed by `owner`, with valid provenance, no address
overflow, and `len` initialized, valid `T` elements throughout the loan.
The caller upholds shared aliasing for `Span` and excludes conflicting
access for `MutSpan` throughout that loan, including foreign access.

Volatile and MMIO operations use explicit access primitives. Their
contracts specify access width, alignment, ordering, and permitted
addresses. Volatile access alone provides neither thread
synchronization nor device completion.

## Foreign interfaces

`extern "C"` declares the target's C calling convention for imports,
exports, and foreign code pointers. A bodyless declaration imports a C
symbol of the given name with pointer type `extern "C" fn(Args) -> R`.
Direct and indirect calls follow the [unsafe call rule](#unsafe-operations).
For example, a C function taking a byte pointer and a `size_t` can be
imported as follows.

```vero
import std.ffi.{Ptr, CSize}

extern "C" fn hash_bytes(ptr: Ptr[u8], len: CSize) -> u32
```

The ABI maps `i8` through `i64` and `u8` through `u64` to the matching
fixed-width C integer types, `int` and `uint` to `intptr_t` and
`uintptr_t` on targets with matching native widths, `f32` and `f64` to
matching C `float` and `double`, and `bool` to C `_Bool`. `Ptr[T]` and
`MutPtr[T]` map to `const T *` and `T *` with compatible pointee layout.
The [`std.ffi` scalar aliases](../stdlib.md#stdffi) follow the target's
C widths and signedness, including that of plain `char`.
Matching C function pointers and `@repr(C)` structs with permitted fields
are supported where the target provides their ABI. `void` is permitted
as a result. Pass native enums, dependent views, owning containers,
and closures through explicit C-compatible
representations and validate before constructing safe values.

`@repr(C)` selects the target's C field order, alignment, and padding.
A layout annotation alone grants neither `Transfer` nor permission
to read padding. At the boundary, each imported value must satisfy
the validity constraints of its declared Vero type. If C can return
a bit pattern outside those constraints, import it through an
ABI-compatible raw type that can represent that pattern and validate
it in the wrapper.

The importer vouches for the foreign declaration, including calling
convention and signature, ownership and destruction, valid ranges,
nullability, and thread access. Callback contracts cover the callable
ABI, environment lifetime, retention, and how release or quiescence
is established. A callback retained beyond the call requires an
independently valid environment and an explicit release protocol.
Unwinding cannot cross the C boundary. A safe wrapper establishes access
and validates inputs and results. The [raw span accessors](../stdlib.md#raw-span-access)
may return null or a non-dereferenceable address for an empty view.
Guard `len() == 0` before calling a C API that requires a non-null pointer
even at length zero.
The caller keeps storage valid through the call and any retention, with
no writes through overlapping aliases to shared storage and no competing
access to exclusive storage. Protection ends after the foreign code and
any retaining agents have stopped accessing it.

Native library names in the manifest's `[ffi] links` array are inputs to
native linking, including those of dependencies used by the build. See
[package manifests](01-syntax-and-modules.md#packages-and-source-files).

## Project and target selection

All commands use the same manifest precedence. An explicit `--manifest PATH`
wins, followed by the nearest `vero.toml` enclosing an explicit target
path, then the nearest one enclosing the current working directory. For
a file target, the search starts in its containing directory. Relative
command-line paths start at the working directory. If discovery finds no
manifest, an explicit single `.vro` file is an anonymous single-file package
with `std` and no external dependencies. Its sole module is executable
if it defines `main`. Directory and bare invocations require a manifest.

`TARGET` selects a participating module directory or a `.vro` file in one
(selecting the whole module). It must belong to the selected package.
An explicitly targeted file excluded from the current build, such as a
`*_test.vro` file under `vero check` or an unlisted dotted file, rejects with
`invalid_source` naming the reason for exclusion.
With no target, `check`, `build`, `run`, and `inspect` select `package.entry`
if present, otherwise `package.root`. An explicit target overrides that
selection. In a manifest package, only `package.entry` supplies an
executable, via its `main`. `test` defaults to all modules in the package.

| Command | Behavior |
|---|---|
| `vero check [TARGET]` | Checks types, ownership, and operational ceilings without native lowering. |
| `vero build [TARGET] [-o PATH]` | Checks and emits a native executable for the entry or a native library for another module. `-o` sets the exact output path. |
| `vero run [TARGET] [-- ARGS...]` | Builds and runs the selected executable. Forwards arguments after `--` in order and returns the program's exit status. A library target is an error. |
| `vero test [TARGET]` | Discovers private `test` blocks, including in `*_test.vro`, and runs tests in isolated processes. |
| `vero fmt [PATH...] [--check]` | Applies canonical, idempotent formatting or checks for drift. |
| `vero inspect [TARGET] [--decl NAME \| --at LINE:COL] [--json \| --api]` | Inspects the checked module, a named declaration, or an operation at a one-based line and Unicode-scalar column in a file target. |

Default output paths are relative to the manifest directory.
An entry executable uses `build/<package-name>` and another module's
library uses `build/<package-name>__<module-id>`, each with its target
platform suffix. The module ID is the canonical root-relative path as
lowercase hexadecimal UTF-8 bytes, using `/` separators and `.` for the
root module. In standalone mode, paths are relative to the source file's
directory and use its stem in place of the package name.

## Diagnostics

Diagnostics identify the primary use and the causal spans, such as
a move and later read, a capture and conflicting loan, the
origin of a dependent result, or a lane-varying exit and the barrier
it bypasses. Report the failure class explicitly.

For a target capability violation, report the required profile or ceiling,
the missing capability, and the transitive call chain from the constrained
entry point through helpers to the offending operation. Export causal
spans for known requirements so traces continue through imported helpers
without exposing their bodies. If checking stops at an interface with
insufficient guarantees, identify the interface and the missing guarantee.
[Slang capability checking](https://docs.shader-slang.org/en/stable/external/slang/docs/user-guide/05-capabilities.html)

| Class | Meaning |
|---|---|
| Invalid source | The program violates a language or declared API rule. |
| Unsupported | The requested construct or target capability is outside the implementation's supported subset. |
| Implementation limit | Checking or required compile-time evaluation exceeds a documented bound. |
| Toolchain/target failure | An admitted compilation cannot complete because of a backend, tool, or target environment failure. |

`--message-format json` writes compiler diagnostics to stderr as JSONL
during compilation. Each object has `schema_version` (integer `1`), `class`
(`invalid_source`, `unsupported`, `implementation_limit`, or
`toolchain_target_failure`), a stable string `code`, and a string `message`.
Optional `primary` is a span with `file`, `line`, `col`, `byte_start`,
and `byte_end`. Lines and Unicode-scalar columns are one-based. Byte
offsets are zero-based with an exclusive end. `related` is an array of
the same spans with a `label` each, in causal or trace order. Every span's
`file` is a canonical absolute path, and its optional `package` gives
the canonical package name when available. Optional `hint` is a string
suggesting a repair.

`vero run` finishes emitting compiler diagnostics before launching the
child and leaves the child's stderr untouched. In JSON mode, `vero test`
emits structured test-result events as JSONL on stdout and captures child
stdout and stderr in event fields.

## Checked-interface inspection (`vero inspect`)

`vero inspect` can render checked interfaces and selected operations
as readable text or structured JSON. It reports resolved signatures,
`from` dependencies, public regions, inferred closure moves and access
intents, `Send`/`Share`/`Transfer`/`Zeroable` facts, and `comptime` and placement
ceilings. Selected-operation inspection may include private details
from the source being inspected.

`vero inspect --api` emits a versioned public interface artifact from
the same checked program. It includes public resolved signatures and
the dependencies, regions, markers, and ceilings that consumers can
rely on, including the checked `may_suspend` fact for calls.
Inferred capture and access details appear there only where they
are part of the public contract. Private field layouts, bodies,
and hidden concrete types stay private. A failed check does not
produce a partial successful artifact.

## Test runner (`vero test`)

`vero test` builds the selected modules in test mode using the ordinary
frontend and runs their [test declarations](01-syntax-and-modules.md#bindings-and-declarations)
by module-qualified ID. Each test runs in its own process. A trapping
assertion fails that test and leaves the runner able to report its ID and
run the others. The command exits nonzero if the build or any test fails.

## Formatter (`vero fmt`)

`vero fmt` rewrites selected source files to canonical layout. It is
idempotent and preserves comments, statement boundaries, and each
block's tail-expression versus discard semantics. `vero fmt --check`
reports formatting drift with a nonzero exit status and writes no files.

By default, formatting covers all participating files, including test
files and files listed for any target in `[build]` or `[build.os.*]`.
`vero fmt PATH...` formats named `.vro` files directly even if excluded
from the current build. Directory paths select participating subtrees,
with manifest discovery starting from the first directory path.
