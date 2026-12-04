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
An `unsafe fn` publishes caller obligations and requires an unsafe call
site. Its implementation uses an unsafe block where it exercises those
obligations. Both forms keep ordinary type, initialization, access,
dependency, and cleanup checking active. A safe wrapper must establish
the contract of every unsafe operation it invokes.

`Ptr[T]` and `MutPtr[T]` carry storable raw addresses. They confer no
bounds, validity, or exclusive access. The caller of a raw operation
establishes provenance, range, alignment, initialization state, and
compatible aliasing for the entire access. A read of initialized
storage requires a valid representation of `T`, including its
discriminant, active payload, and scalar validity constraints.

| Unsafe operation | Ownership and initialization |
|---|---|
| `Ptr[T].read_copy(self) -> T` | Requires `T: Copy` and an initialized source. Leaves the source initialized. Also available on `MutPtr[T]`. |
| `MutPtr[T].read_move(self) -> T` | Transfers the initialized owner. The caller vouches that the source is now uninitialized, including any separate cleanup bookkeeping, and prevents further reads or destruction until reinitialized. |
| `MutPtr[T].write_init(self, take v: T) -> void` | Requires an uninitialized destination. Transfers `v` into the slot and makes it initialized. |
| `MutPtr[T].write_replace(self, take v: T) -> T` | Requires an initialized destination. Installs `v` and returns ownership of the old value. Discarding the returned owner destroys it normally. |

A safe view made from an address additionally needs backing storage
and a checked dependency covering every use. Raw storage, custom
allocators, OS and hardware operations, and SIMD or vendor intrinsics
expose their obligations at this boundary.

Volatile and MMIO operations use explicit access primitives. Their
contracts specify access width, alignment, ordering, and permitted
addresses. Volatile access alone provides neither thread
synchronization nor device completion.

## Foreign interfaces

`extern "C"` declares the target's C calling convention for imports,
exports, and foreign code pointers. Permitted ABI types are
target-supported C-compatible scalars, raw pointers, matching
`extern "C"` function pointers, and `@repr(C)` structs whose fields
are themselves permitted and whose by-value ABI the target supports.
`void` is permitted as a result. Pass native enums, dependent views,
owning containers, and closures through explicit C-compatible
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
Unwinding cannot cross the C boundary. Imported calls with
obligations the checker cannot establish require `unsafe`. A safe
wrapper establishes access and checks inputs and results, and keeps
storage protected until every retaining callback or external agent has
stopped accessing it.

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
