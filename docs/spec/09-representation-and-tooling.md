# 9. Representation and Tooling

## One authoritative checked program

One checker resolves names, types, and calls, then tracks initialized
places, active access, view dependencies, and cleanup together. The
checked program records ownership acquisition, capture intents,
disjointness, result dependencies, task and launch obligations, and
target capabilities. Separate compilation exports the public facts
callers can use without exposing private bodies.

Each checked body produces generic mid-level IR (MIR). Ownership, capture
and suspension analyses use its control flow, including cleanup paths.
Specialization substitutes types and constants and applies already-checked
refinements. Lowering never rescans source to recover meaning or rechecks
a specialized body. It preserves evaluation order, moves, typed failures,
cleanup and declared numerical policy.

The host and device paths share MIR verification. Host lowering can use
general control flow and emits LLVM 23 IR directly. Device lowering keeps
structured selections and loops for Metal and CUDA source or Vulkan SPIR-V.
The compiler targets the host CPU, [freestanding AArch64 libraries](#freestanding-aarch64-libraries)
and supported GPUs. Tensor placement is reserved.

At joins preserve possible backing dependencies separately from access
authority, stored cell contents and the dependencies of earlier loads.
Iteration checking must reach a fixed point without enumerating runtime
positions. A lost coordinate cannot imply offset zero or erase a
proved disjoint split. The checked program records nonlocal transfers
and their ordered cleanup across traversal and execution boundaries.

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
storage, SIMD vectorization, or parallel partitioning. Direct traversal
preserves source order and early exits. GPU lowering honors explicit
in-place APIs without hidden buffer copies.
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

`Ptr[T]` and `MutPtr[T]` from [`std.mem` or `std.ffi`](../stdlib/memory.md#stdmem)
carry storable raw addresses. They confer no bounds, validity, or
exclusive access. Null construction, null testing, pointee casts, and
conversion from a mutable to a read-only pointer are safe address
operations. Casting preserves the address and its provenance and grants
no authority to dereference it. The caller of a raw memory access
establishes provenance, range, alignment, initialization state, and
compatible aliasing for the entire access. A read of initialized
storage requires a valid representation of `T`, including its
discriminant, active payload, and scalar validity constraints.

The current compiler rejects raw loads and stores when the pointee type
might carry a dependent view. An address alone cannot establish the
backing dependencies of such a value.

| Unsafe operation | Ownership and initialization |
|---|---|
| `Ptr[T].read_copy(self) -> T` | Requires `T: Copy` and an initialized source. Leaves the source initialized. Also available on `MutPtr[T]`. |
| `MutPtr[T].read_move(self) -> T` | Transfers the initialized owner. The caller vouches that the source is now uninitialized, including any separate cleanup bookkeeping, and prevents further reads or destruction until reinitialized. |
| `MutPtr[T].write_init(self, take v: T) -> void` | Requires an uninitialized destination. Transfers `v` into the slot and makes it initialized. |
| `MutPtr[T].write_replace(self, take v: T) -> T` | Requires an initialized destination. Installs `v` and returns ownership of the old value. Discarding the returned owner destroys it normally. |
| `Ptr[T].read_volatile(self) -> T` and `MutPtr[T].read_volatile(self) -> T` | Requires `T: Copy`. Performs one volatile read of the pointee at its natural width and alignment; the source is left initialized. |
| `MutPtr[T].write_volatile(self, v: T) -> void` | Requires `T: Copy`. Performs one volatile write of the copied value at its natural width and alignment. |

The [owner-backed raw span constructors](../stdlib/memory.md#raw-span-access)
take `owner: Owner` for `Ptr.from_raw_parts` and `mut owner: Owner`
for `MutPtr.from_raw_parts`.
The owner supplies the checked shared or exclusive backing loan, respectively.
Both results are `from owner`. A safe wrapper returning `view [T] from self`
establishes that dependency with `Ptr.from_raw_parts(self, ...)`.
Returning a view of a callee-local owner rejects under
[ordinary escape checking](02-ownership-and-borrowing.md#dependent-views).

`len` counts elements and must be nonnegative.
A null pointer is permitted only for an empty view. For a nonempty view,
the pointer must be aligned for `T` and the range must lie within one
live allocation backed by `owner`, with valid provenance, no address
overflow, and `len` initialized, valid `T` elements throughout the loan.
The caller upholds shared aliasing for `view [T]` and excludes conflicting
access for `view mut [T]` throughout that loan, including foreign access.

`Ptr.from_static_raw_parts(ptr, len)` instead gives the shared view a
[program-long origin](02-ownership-and-borrowing.md#dependent-views)
without an owner parameter. For nonempty views the same range, provenance,
alignment, and validity conditions apply, and the caller guarantees one
allocation of initialized, immutable storage for the entire program,
including against foreign writes. Any backing dependencies carried by
its elements must also be valid for that program-long shared access.
The same length and empty-view rules apply.

Volatile and MMIO operations use explicit access primitives. Their
contracts specify access width, alignment, ordering, and permitted
addresses. Volatile access alone provides neither thread
synchronization nor device completion. The volatile primitives above
access exactly one `T` at its natural alignment, emit volatile loads
and stores that the backend must not elide, merge, or reorder relative
to other volatile accesses, and leave the storage's initialization
state unchanged. They are the building blocks for device registers;
polling loops and completion still belong to the caller.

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
The opaque C `void` pointee `CVoid` is valid as a raw pointer pointee
and cast destination. It has no size, values, or dereference operations.
`Ptr[CVoid]` maps to `const void *` and `MutPtr[CVoid]` to `void *`.
To pass a NUL-terminated byte literal to an API taking
`const char *`, use `b"ok\0".as_ptr().cast.[CChar]()`.
The [`std.ffi` scalar aliases](../stdlib/memory.md#stdffi) follow the target's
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
and validates inputs and results. The [raw span accessors](../stdlib/memory.md#raw-span-access)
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

Manifest discovery normally starts with an explicit `--manifest PATH`,
followed by the nearest `vero.toml` enclosing an explicit target
path, then the nearest one enclosing the current working directory. For
a file target, the search starts in its containing directory. Relative
command-line paths start at the working directory. If discovery finds no
manifest, an explicit single `.vro` file is an anonymous single-file package
with `std` and no external dependencies. The canonical real path of the
source file identifies both the anonymous package and its sole module
for test IDs and `vero inspect --api`. The module is executable if it
defines `main`. Directory and bare invocations require a manifest.
See [explicit formatter paths](#formatter-vero-fmt) for per-path discovery.

The CLI defaults to the host. Only `build --freestanding` selects a
different CPU target. Manifest OS and architecture selectors choose
files for the selected target; they do not request cross-compilation.

`TARGET` selects a participating module directory or a `.vro` file in one
(selecting the whole module). It must belong to the selected package.
An explicitly targeted file excluded from the current build, such as a
`*_test.vro` file under `vero check` or an unlisted dotted file, rejects with
`invalid_source` naming the reason for exclusion.
With no target, `check`, `build`, `run`, and `inspect` select `package.entry`
if present, otherwise `package.root`. An explicit target overrides that
selection. In a manifest package, only `package.entry` supplies an
executable, via its `main`. A hosted build of the configured entry without `main`
is an `invalid_source` error, whether selected by default, directory or
file. Omit `package.entry` for a library-only package. `test` defaults to
all modules in the package.

| Command | Behavior |
|---|---|
| `vero init [DIR] [--name NAME] [--lib]` | Creates `vero.toml`, a source file and a matching `_test.vro` file without overwriting existing files. |
| `vero check [TARGET \| --all]` | Checks types, ownership, and operational ceilings without native lowering. `--all` selects every participating module in the package, including unimported modules, but not test-only files. |
| `vero build [TARGET] [-o PATH] [--opt LEVEL]` | Checks and emits a native executable for the entry or a native library for another module. `-o` sets the exact output path. |
| `vero build [TARGET] --freestanding aarch64-none-elf --export NAME` | Emit a [restricted static library](#freestanding-aarch64-libraries). Repeat `--export` to select more symbols. Supports `-o` and `--opt`. |
| `vero run [TARGET] [--opt LEVEL] [-- ARGS...]` | Builds and runs the selected executable. Forwards arguments after `--` in order and returns the program's exit status. A library target is an error. |
| `vero test [TARGET] [--filter TEXT] [--list] [--opt LEVEL]` | Discovers private `test` blocks, including in `*_test.vro`, and runs tests in isolated processes. |
| `vero fmt [PATH...] [--check]` | Applies canonical, idempotent formatting or checks for drift. |
| `vero lsp` | Serves the Language Server Protocol over standard input and output. |
| `vero inspect [TARGET] [--decl NAME] [--json \| --api \| --public]` | Inspects the checked module or a named declaration. `--api` selects the public interface. |
| `vero inspect FILE --at LINE:COL [--json]` | Inspects the operation at a one-based line and Unicode-scalar column. |
| `vero inspect [TARGET] --mir [--opt LEVEL] [--decl NAME] [--json]` | Shows checked definitions, or reachable host instances with `--opt`. |
| `vero inspect [TARGET] --llvm [--opt LEVEL] [--decl NAME] [--json]` | Shows the IR supplied to LLVM, grouped by codegen unit. |
| `vero inspect [TARGET] --layout [--decl NAME] [--json]` | Shows concrete host layouts for structs and enums. |

`vero init` defaults to the current directory and uses the directory name
as the [package name](01-syntax-and-modules.md#packages-and-source-files)
unless `--name` supplies one. An executable starts with `entry = "src"`,
`src/main.vro` and `src/main_test.vro`. `--lib` omits the entry and creates
`src/lib.vro` and `src/lib_test.vro` instead.

`build`, `run` and `test` accept `--opt 0`, `1`, `2` or `3` for native
program code and C adapters. The default is `2` (LLVM `-O2`). Use `--opt 0`
for a faster edit cycle. The shared runtime stays optimized at level 2.
Changing levels does not disable language checks. Unknown flags are usage
errors (exit status 2); `run` passes arguments after `--` through unchanged.

A hosted native library emits the selected module's concrete public functions,
including re-exported functions and public inherent methods of exported
nominal types. Public module aliases expose their checked exports in turn.
Generic and scoped-callable bodies specialize when reached by checked calls;
accessors lower at their use sites. Private imports do not make their
functions exports. Reachable helpers still compile, and explicit C exports
in the loaded module graph remain roots. This does not define a stable Vero
binary ABI.

Default output paths are relative to the manifest directory.
An entry executable uses `build/bin/<package-name>` with its target
platform suffix. A non-entry module's library uses
`build/lib/<package-name>-<hash><lib-suffix>`, with the target library
suffix. The hash is the first 16 lowercase hexadecimal digits of
SHA-256 over the UTF-8 canonical target triple, one zero byte, and the
UTF-8 canonical root-relative module path. Use `/` separators and
`.` for the root module. In standalone mode, output paths are relative
to the source file's directory under `build/bin/` or `build/lib/`, using a
prefix of the source stem truncated to at most 64 UTF-8 bytes at a scalar
boundary followed by `-<hash>` (with the source file's canonical real path
as the module path in the hash) plus the target platform suffix.

## Freestanding AArch64 libraries

A supplier can build selected C exports for a platform with no operating
system. For example, save this as `counter.vro`:

```vero,check
extern "C" fn increment(value: u32) -> u32 {
    return value + 1
}
```

```sh
vero build counter.vro --freestanding aarch64-none-elf --export increment -o counter.a
```

The result is a static archive of little-endian AArch64 ELF code, not
an executable. The platform calls `uint32_t increment(uint32_t)`. It owns
entry, stack, initialization, memory map and final linking. It must provide
`_Noreturn void __vero_fault(void)` if referenced. For example, incrementing
`0xffffffff` transfers control to this handler, without writing a diagnostic,
unwinding or returning. The handler must not unwind or return. The build
doesn't prove the absence of faults.

- The target selects OS `none`, architecture `aarch64` and CPU execution
  space `host`, including in dependencies and `comptime if`. Use LLVM 23
  with AArch64 support, `opt`, `clang`, `llvm-ar` and `llvm-readobj`.
  No hosted sysroot, manifest link libraries or native cache entries
  supply code. The compiler never falls back to a hosted build.
- Name at least one distinct `extern "C"` definition in the selected
  module. Only these names are roots, even if the module contains
  `main`, other C exports or public Vero functions. Source checking
  still applies throughout the selected module graph. The initial C ABI
  supports 32- and 64-bit integers, `int`, `uint`, `f32`, `f64`, pointers
  and void returns. Narrow scalars and by-value records require adapters
  and are unsupported.
- The compiler checks specialized operations, including helpers and
  cleanup, **before** optional optimization. Ordinary control flow,
  checked scalar arithmetic, fixed storage and raw access are available.
  Hosted I/O, allocation, task and device services, foreign imports
  and unresolved indirect calls are unsupported. An unrelated logger
  is fine; calling it from a reachable destructor is not. A successful
  hosted `check` or a `pure` declaration doesn't establish this contract.
- The compiler checks the archive's target, definitions, imports and
  allocatable sections. Even a compiler-generated helper such as
  `memcpy` must not become an undeclared import. The platform must
  separately check the **linked image**, including other objects and
  any startup sections. See the [executable example](../../tests/README.md#freestanding-aarch64).

## Local caches

A successful `check` records the files in every root-package module loaded
for the selection, including transitive imports. Editing an unrelated
module’s contents does not invalidate that result. Changing a loaded file,
adding or removing one in a loaded module, or changing the root manifest,
module topology or import resolution requires a fresh check. Dependency
edits require revalidation. The compiler can recheck just the dependency
and reuse the caller’s successful check if the import routes and checked
facts still agree. Identical written signatures alone are insufficient:
a body edit can change `may_suspend`, and adding `@must_use` can invalidate
callers that discard a result. `inspect` reuses a rendered answer
only for the same query and matching sources, since even a private edit
can shift locations. `inspect --llvm` always regenerates the IR because it
also depends on the sysroot and partitioning policy. Neither cache supplies
checked bodies for lowering.

Native builds resolve imports before looking up an artifact. The key
includes every source file in each loaded module, including private
bodies and imports inside functions. Editing an unimported module alone
does not require a rebuild. After a change to a loaded file, the compiler
checks and lowers the selected program again. If the generated LLVM IR, C
adapters, runtime and link inputs still match a cached build under the
same toolchain and options, it can reuse that binary.

Levels 0 and 1 split eligible executables and test harnesses into codegen
units for faster edits. Levels 2 and 3 default to whole-program compilation.

When partitioning an executable or test harness, the compiler groups
specialized functions into stable, weighted codegen units, with a separate
unit for glue code.
It estimates compilation cost from MIR operations and control flow, favors
nearby callers and callbacks, and splits large groups by stable symbol
identity. A single file can span several units. Recursive callers share a
unit with their direct helpers that take arguments by address. Optimized
builds follow those helper calls transitively so LLVM can analyze stack
use across modules.

In split level 0 builds, the glue unit stores trap line and column numbers.
Moving code to a different line can then reuse the function’s object file
while updating the location reported by a trap. The file name and trap
message still contribute to the function’s unit.

In split builds, a unit can include small scalar functions and primitive
mask operators for inlining. Imported bodies contribute to the unit's cache
key, so an edit can invalidate callers too. The compiler reuses unchanged
objects from `.vero-cache/v1/cgu/`, compiles changed units in parallel and
relinks. ThinLTO instead uses LLVM's combined index and import-aware object
cache. Whole-program builds, static libraries, builds requiring C ABI
adapters and programs with only one group compile as one unit.

`--no-cache` or `VERO_NO_CACHE=1` bypasses compiler and native caches.
If `LIBRARY_PATH`, `CPATH` or `C_INCLUDE_PATH` contains a relative or empty
search entry, the working directory contributes to the native cache key.
The key includes manifest link lists, **not the contents of external native
libraries**. If you replace one in place, use `--no-cache` for each affected
build, run or test, or remove the package’s `.vero-cache` before resuming
cached builds. A bypass does not refresh an old artifact.

### Compiler timings

Add `--timings` to `check`, `build`, `run`, `test`, `fmt` or `inspect` to
report elapsed time, worker CPU time, phases and cache reuse on stderr.
`VERO_TIMINGS=1` enables the same report. For `run` and `test`, the report
precedes execution and excludes the program or tests. Phases can overlap;
do not add them to estimate elapsed time.

With `--message-format json`, distinguish the report from diagnostics by
`"event":"timing"`. The version 1 record includes `wall_ms`, `worker_cpu_ms`,
`phases` (milliseconds), `check_cache_hit`, `native_cache_hit`, `changed_cgus`,
`total_cgus` and `emitted_bytes`. `db_hits` and `db_misses` count database
reuse separately from `cgu_cache_hits` and `cgu_cache_misses`. The report
also lists `sysroot_components`. A native cache hit can skip emission
entirely. Bypassing a cache is not a lookup miss. Use `--json` separately
to request structured inspection on stdout.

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

| Class | Meaning |
|---|---|
| Warning | Advice on a valid program, such as an [unread result](04-control-and-errors.md#discarding-values) (V1012). Does not change exit status. |
| Invalid source | The program violates a language or declared API rule. |
| Unsupported | The requested construct or target capability is outside the implementation's supported subset. |
| Implementation limit | Checking or required compile-time evaluation exceeds a documented bound. |
| Toolchain/target failure | An admitted compilation cannot complete because of a backend, tool, or target environment failure. |

`--message-format json` writes compiler diagnostics to stderr as JSONL
during compilation. Each object has `schema_version` (integer `1`), `class`
(`warning`, `invalid_source`, `unsupported`, `implementation_limit`, or
`toolchain_target_failure`), a stable string `code`, and a string `message`.
Optional `primary` is a span with `file`, `line`, `col`, `byte_start`,
and `byte_end`. Lines and Unicode-scalar columns are one-based. Byte
offsets are zero-based with an exclusive end. `related` is an array of
the same spans with a `label` each, in causal or trace order. For on-disk
sources, `file` is a canonical absolute path. Compiler-bundled sources
use a logical path under `<std>/`, not a path on disk. The optional
`package` gives the canonical package name when available. An optional
`hint` suggests a repair.

`vero run` finishes emitting compiler diagnostics before launching the
child and leaves the child's stderr untouched. In JSON mode, `vero test`
writes [test events](#test-runner-vero-test) on stdout.

## Checked-interface inspection (`vero inspect`)

`vero inspect` can render checked interfaces and selected operations
as readable text or structured JSON. It reports resolved signatures,
`from` and `<=` effects by result component and source selector, public
regions, inferred closure moves and access intents, implied signature
requirements, `Storable`/`Send`/`Share`/`Transfer`/`Zeroable` facts, and `comptime` and placement
ceilings. Selected-operation inspection may include private details
from the source being inspected.

Both `vero inspect --public` and `vero inspect --api` preserve explicit
additions such as `portable[f64]` and `kernel[gpu, f64]`. The API's
`additional_capabilities` array lists only those additions. An empty array
on `portable fn precise(x: f64) -> f64` does not mean baseline only: the
[ceiling](08-concurrency-and-compute.md#operational-ceilings) also includes
the capabilities of the instantiated signature. Changes to either part
change the interface checked by importers.

Both commands preserve public
`lends(...)` requirements and guarantees, including trait and implementation
methods, operation projections, formal substitutions and `<=` growth.
An implementation shows method signatures that refine the trait's
result sources or declare lending contracts. In JSON these appear as
`signature` and `from_sources` on the corresponding `method_effects`
entries. Without a refinement, read the result sources from the trait.
Changing a guarantee can invalidate callers even when the value types
stay the same.

`vero inspect --public` renders only the public interface as readable
text. Both this view and `vero inspect --decl Event` list enum cases in
declaration order, including positional types and named fields. For
example:

```text
pub enum Event {
    Stop,
    Ready(),
    Start(int),
    Move { from_id: app/left::Id, to_id: app/right::Id },
}
```

Match `.Stop` without parentheses and `.Ready()` with them. The labels
`app/left::Id` and `app/right::Id` distinguish two types named `Id` by
their dependency routes from package `app`. Non-root modules add a module
path before the type name. These are display labels, not import syntax:
in `app`, use `import left.Id as LeftId` to name the first type. Use
`--api` for resolved package and module identities.

Adding a case can break an exhaustive match. Inspection doesn't enumerate
callers or specify wire tags or rollback behavior. Test those contracts
separately, for example by decoding a byte and checking the outcome.

A `[may suspend]` annotation marks a call that may suspend, even
when the body handles every error. On a trait method this describes
the dispatch contract; `[default may suspend]` describes the default
body separately. An implementation lists its possibly suspending
methods, including inherited defaults. For bodies without conditional
requirements, `[parks]` and `[blocks]` distinguish possible fiber parking
from synchronous blocking. Both can appear. Defaults and implementations
prefix these labels with `default` or the method name.

When direct calls depend on the arguments, `--public` also shows the
requirements, for example `[conditional: A.Work.go, drop B, callback f]`.
Here `A.Work.go` means dispatch of `Work.go` on type parameter `A`.
Parameterized traits retain their arguments, as in `A.Work[int].go`.
`base parks` and `base blocks` mark effects that remain possible even
when all requirements resolve to non-suspending operations. Defaults use
`[default conditional: …]`; implementations name the method, for example
`[run conditional: callback f]`.

`vero inspect --api` emits a versioned public interface artifact
(indented JSON) from the same checked program. The artifact has top-level
`schema_version` (currently `1`), `package_id`, `module_id`,
`declarations`, and optional `impls` and `module_exports`. It includes
public resolved signatures and
the dependencies, regions, markers, and ceilings that consumers can
rely on, including the checked `may_suspend` fact for calls. Functions,
accessors and implementation methods report `may_park` and `may_block`
for all valid arguments. Trait defaults report `default_may_park` and
`default_may_block` separately from the dispatch contract.

Functions, accessors and implementation `method_effects` entries with
argument-dependent suspension include `conditional_effects`. Trait methods
report the default body's requirements as `default_conditional_effects`.
Each object contains the base booleans `parks` and `blocks` and a
`requirements` array sorted by `parameter`, `kind`, `trait` and `method`.
`callback` names a value parameter by its public declaration, including
when an implementation renames it. `drop` and `method` name a type
parameter (the argument name for `some Trait`). Only `method` includes
`trait` (including any type arguments) and `method`. For example,
changing a private helper to call a
different callback changes `{"kind": "callback", "parameter": "a"}` to
`{"kind": "callback", "parameter": "b"}` even if `may_suspend` stays true.

Each `from_sources` entry records its `param`, `inherited`, `shape`, source `selector`,
result `component`, and display `text`. A `shape` source sets both booleans;
`value` sets only `inherited`. View-struct field sources appear
as field components and in the rendered signature. In public output,
result field indices count only published fields. Dependencies behind
a private field or opaque type are reported conservatively on the
enclosing visible component, without exposing the hidden layout.

Function declarations report [action restrictions](06-callables-and-erasure.md#action-restrictions)
in the rendered signature and as `pure` (boolean) and `via` (parameter
name or null). These fields describe declared guarantees, not a summary
of operations observed in the body. An unmarked private helper checked
on behalf of a pure caller does not acquire a public restriction.

Struct and enum declarations include `loan_carriers`. For example,
`{"direct": true, "parameters": ["T"]}` means the type can carry
a loan independently of its arguments and can also pass through a
loan carried by `T`. Parameters are listed once in declaration order.
An unresolved associated type that might carry a loan counts as direct.
This is a possibility across all fields and variants, not proof that
a particular value borrows. Use `from_sources` to identify possible
backing at a call.

For view types, human output shows the same facts as
`[loans: direct, via T]`. A view declaration with only independent
storage shows `[loans: none]`. Check `storable` for the
[independent storage](03-data-and-containers.md#independent-storage)
guarantee under the declaration's bounds. A generic view can qualify at
a particular instantiation even if the declaration doesn't guarantee it
for every argument. A private field edit can change both facts. A method
can still lend the receiver's own storage in either case.

For accessors, `yield` records the intent, type and `always` guarantee.
Inferred capture and access details appear there only where they
are part of the public contract. Private field layouts, bodies,
and hidden concrete types stay private. A failed check does not
produce a partial successful artifact.

### Inspecting generated code and layout

Use one representation view at a time. These views can show implementation
details, including private fields. They cannot be combined with `--public`,
`--api` or `--at`. Select the module defining the item, not a facade that
re-exports it. Use `--decl` to narrow the view; if several methods share
a name, choose a qualified name from the diagnostic.

- `--mir` verifies and prints the selected module’s generic bodies. With
  `--opt 0` through `--opt 3`, it shows reachable specialized host bodies
  instead. The profiles share this lowering, so the MIR may be identical.
  A definition with no reachable host instance contributes no body.
- `--llvm` uses the host sysroot and the requested build profile (default
  `2`; JSON records `opt: null` when omitted). It shows the compiler’s
  input to LLVM, **before** LLVM optimization, not final machine code.
  With `--decl`, only matching concrete definitions
  are shown. Use the unfiltered view to compare whole codegen units.
- `--layout` shows byte sizes, alignments, field offsets, enum tags and
  payloads, and how arguments are passed. A generic declaration needs a
  concrete instance. This describes the current target, not a stable ABI.

With `--json`, each view reports `schema_version` (currently `1`),
`compiler_revision`, `mode` and one collection: `bodies` for MIR, `modules`
for LLVM or `types` for layouts. LLVM modules include the unit `stem`, IR
text, byte count and SHA-256 hash. Unlike the public interface artifact,
these views can change with compiler internals.

## Test runner (`vero test`)

`vero test` runs the selected modules' [test declarations](01-syntax-and-modules.md#bindings-and-declarations)
by module-qualified ID, one process per test. Modules in the tested
package can import test-only files from within that package, even when
the imported modules' tests were not selected to run. Dependency
packages compile without their test files or test declarations.

`--filter TEXT` selects a case-sensitive substring of the decoded name
or the complete ID. An explicit filter that matches no tests fails with a
diagnostic, including with `--list`. Without a filter an empty selection
is valid.

`vero test --list` discovers tests and prints one ID per line on stdout
without type-checking bodies, compiling a harness or executing tests.
With `--message-format json`, each line is a JSON object with
`schema_version: 1`, `event: "test_list"` and the string `id`. Listing
emits neither test results nor a summary.

The runner may reuse a compiled harness for the same ordered selection of
tests. It never reuses test results: every invocation runs each selected
test again, even when only its input data changed. Use `vero test --no-cache`
to bypass the compiler and native artifact caches.

An infallible test passes on normal return confirmed by the harness. A
fallible test passes on `Ok(())` confirmed by the harness; `Err(e)` fails
the test and reports `e` via `Debug`. A trap, signal termination, or
premature child process exit before harness confirmation (even with exit
status zero, such as via C `_Exit(0)`) records a `"trap"` failure with a
diagnostic message, and the runner continues with the remaining tests. The
command exits nonzero if the build or any test fails.

`vero test --message-format json` writes one JSON object per line on
stdout, with one `test_result` per completed test and a final
`summary` after all tests run. A build failure emits compiler
diagnostics on stderr and no test events. Every test event includes the integer
`schema_version` (`1`) and the string `event` (`"test_result"` or
`"summary"`).

| Event | Fields |
| --- | --- |
| `test_result` | `id` (string), `status` (`"pass"`, `"fail"` for a typed error, or `"trap"`), `duration_ms` (nonnegative integer), optional `error` (string rendered via `Debug` for a typed error or containing the trap message), and `stdout_b64` and `stderr_b64` (standard padded base64 strings of the exact child bytes, including non-UTF-8 output). |
| `summary` | `passed`, `failed`, and `trapped` (nonnegative integer counts for the three statuses), and `duration_ms` (nonnegative integer elapsed milliseconds for the run). |

The ID string encodes a compact JSON array of three strings in order:
canonical package identity, module identity within that package, and
decoded test name. For a manifest package these identities are the
manifest's canonical real path and the module's canonical root-relative
path, with `/` separators and `.` for the root module. In standalone
mode both identities are the canonical real path of the source file.

## Recovery during edits

Recovery uses token-only fences. A missing operand, separator or closing
delimiter must not swallow a following argument, statement or declaration.
Use delimiters and the local token sequence, not names, inferred types or
lookup in another module, to decide where to resume. Preserve independent
siblings. If the parent of a surviving subtree is disputed, record
`Uncertain` parentage rather than assigning it to a guessed handler,
closure or declaration. Recovery trees are not checked programs.

A damaged edit must be stable: formatting cannot insert a guessed repair,
change the disputed parent or shift a recovery fence. Leave damaged syntax
unchanged when no safe formatting edit exists. Strict checking still
reports the parse error.

## Formatter (`vero fmt`)

`vero fmt` rewrites selected source files to canonical layout. It is
idempotent and preserves comments, statement boundaries, and each
block's tail-expression versus discard semantics. `vero fmt --check`
reports formatting drift with a nonzero exit status and writes no files.
The formatter prepares all edits before writing. A parse error leaves
the selection unchanged. Each changed file is replaced atomically;
an I/O failure on a later file does not roll back earlier replacements.

By default, formatting covers all participating files, including test
files and files listed for any target in `[build]`, `[build.os.*]`,
`[build.arch.*]`, or `[build.target.*.*]`.
`vero fmt PATH...` formats named `.vro` files directly even if excluded
from the current build. Directory paths select participating subtrees.
Without `--manifest`, each explicit path uses its own nearest enclosing
manifest, independently of the other paths. A file with no enclosing
manifest is standalone. A directory without an enclosing manifest
is an error.

## Language server (`vero lsp`)

The server uses open document contents in place of saved files. It
reports diagnostics and provides completion, hover, go to definition,
references, call hierarchy, document and workspace symbols, rename
and document formatting.

Workspace symbols discover unopened packages. On request, references
and incoming calls check the defining package and discoverable workspace
and loaded packages that depend on it. This includes unopened modules
and uses the host target and current overlays. Local references stay
local. Results combine production and test uses, counting a shared site
once per target even when both builds resolve it. A site can name two
different targets if a test file shadows an import. The server logs a
warning for skipped checks and returns the sites it could verify.
These searches do not publish diagnostics for unopened consumers.

Call hierarchy groups explicit calls by enclosing named function,
method or test, including calls inside closures and constant expressions.
Outgoing calls show the other direction. Imports and passing a function
as a value are references, not calls. A call through a trait or erased
receiver names the resolved method contract; the server does not guess
runtime implementations or indirect callback targets. Only declarations
with editor-openable source files participate.

Rename supports unambiguous `let` and `var` locals, eligible package
declarations and struct fields. For cross-file edits the server checks
participating callers, including unopened files, and verifies the proposed
edits before returning them. It declines the rename if production and test
builds disagree about which shared references name the declaration, for
example when a test-only declaration shadows a wildcard import.
Edits stay within the defining package. The
server declines a rename that would break a known open consumer rather
than editing a dependency or the standard library. See the
[editor guide](../../editors/README.md).
