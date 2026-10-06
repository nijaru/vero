# Roadmap

Status: design-first, CPU-first development sequence, not a promise to deliver
every future feature. [core-design.md](core-design.md) owns the next-core
contract; [language.md](language.md) owns currently implemented behavior. The
old compiler, corpus, and provider-backed-release plans are superseded; there
is no alternate `general-v0` dialect to preserve.

Kero should eventually serve ordinary tools, resource-conscious services,
compute runtimes, and low-level systems code. Those workloads should expose
architectural mistakes, not combine into an enormous first release.

## First qualification workload: a file parser/indexer

The current baseline is the synchronous [record parser](../examples/README.md).
It reads a bounded file, retains owned input plus record offsets, and lends
checked views for reporting. Native integration checks include malformed and
truncated input as well as success cases. This is application-level dogfooding,
not a self-hosting compiler project.

The workload should exercise:

- functions and a real cross-module call;
- records, a payload variant, exhaustive branching, and typed failure;
- owned bytes, bounded slices, and a growable collection; validated text has
  a distinct designed contract, not an implicit interpretation of bytes;
- immutable reads, local mutation, ownership transfer, and views anchored to
  the retained input;
- cleanup on success and early error return;
- useful source-located errors for an invalid borrow, invalid mutation, or
  unsupported operation.

Choose the smallest concrete input format that exposes those relationships.
Do not begin with a package registry, complete JSON ecosystem, async server,
tensor framework, or a collection of unrelated showcase programs.

## 1. Establish the executable foundation

The clean-sheet Rust frontend replaces the old source-shape scanners and
competing semantic implementations. The complete checked CPU subset now lowers
through MLIR/LLVM with an explicit runtime boundary for values, access modes,
cleanup, traps, and errors. Rust source emission is retired; there is no partial
MLIR path or execution fallback. Mojo integration is not required. The host,
backend, and internal runtime are implementation choices, not interoperability
promises. Keep one checked boundary as the surface grows.

The implemented [subset](language.md) combines parsing, resolution, type/access
checking, and elaboration into one checked semantic program. Ownership, errors,
cleanup, and numeric rules must continue to develop together, with unsupported
forms rejected explicitly.

The macOS arm64 and Debian 13 Linux arm64 routes execute the parser workload
and pass the full gates. Linux evidence comes from an OrbStack container;
translated x86-64 still has an unresolved runner failure. This establishes the
initial executable foundation, not broad hardware support or full compiler
soundness; see [verification](conformance.md). Do not freeze an artifact wire
format merely to prove in-process compiler ownership.

**Exit evidence:** the real CLI succeeds and reports malformed input correctly;
important illegal programs are rejected; normal/error cleanup is exercised;
native behavior agrees with an independently specified expected result.
Helper tests and fixture totals do not substitute for this evidence.

## 2. Design the combined core, then implement it

Review ownership, parameter access, borrowed types and storage, matching,
generics, methods, captures, cleanup, numerics, and byte/text boundaries together
before compiler changes. Predict ordinary needs from established programming
patterns; do not require each predictable capability to be rediscovered by a
single qualification workload. The next-core contract resolves those shared
relationships before its features land.

Implementation follows semantic dependency, not a feature showcase:

1. Preserve declaration-checked access and generic/origin facts in one checked
   model; separate taking ownership from binding writability.
2. Implement references, shared/exclusive views, stored borrowing, reborrowing,
   matching/destructuring, and cleanup under that model.
3. Implement generic data, ordinary methods, requirements, and callable capture
   contracts without introducing builtin-only privileges or lifetime erasure.
4. Migrate numeric, collection, text, error, and resource APIs to their designed
   contracts, then qualify their combined behavior and tooling.

Each delivered slice includes source checking, diagnostics, checked facts,
complete native lowering, caller migration, and meaningful conformance evidence.
The existing CLI must never accept a partial second language or fall back to a
source-scanning executor. Implementation probes test the design; they do not
silently determine semantics. Changes to the contract require explicit review
at its owner. No version/stability milestone is implied.

Broaden CPU qualification from the exercised routes. A later narrow ABI
import/export remains justified by ordinary embedding needs; header generation,
callback retention, allocator pairing, and foreign failure translation are
separate from scalar ABI shape. Direct Mojo integration is not a milestone.

## 3. Probe later constraints before stabilizing affected contracts

CPU-first does not mean freezing CPU-only assumptions. Revisit these checkpoints
before the indicated interfaces become difficult to change:

| Later workload | Qualification before stabilization | Not required now |
|---|---|---|
| Compute runtime | One real kernel/host boundary; representation and buffer access held through actual completion | Tensor framework, all vendors, distributed training |
| Freestanding/OS code | One payload with explicit entry/linking, runtime dependencies, layout, and volatile/raw access | OS stdlib, driver framework, complete privileged API |
| Concurrent services/tools | One bounded queue/resource handoff with cancellation and fallible shutdown | Universal scheduler, async syntax, actors |
| Foreign embedding | One import and export with ownership and allocator pairing | Native C++/Mojo package imports, stable Kero ABI |
| Agent-assisted development | Structured diagnostics and symbols from the ordinary compiler | Persistent semantic service, plugin ABI, semantic-diff platform |

A bounded accelerator probe should precede freezing layout, device eligibility,
or external-completion contracts—not every CPU feature. Likewise, a
freestanding probe precedes claiming the runtime can be omitted. Failed probes
may require local redesign; ignoring these questions until public stabilization
would be more expensive.

## Deferred directions, not active specifications

Async/concurrency, atomics, networking, FFI, SIMD/GPU kernels, freestanding
profiles, WebAssembly, broader targets, verification tools, package
infrastructure, and self-hosting remain possible. No settled syntax, runtime,
provider architecture, release gate, or delivery date is implied.

Keep future roadmap items at the level of workloads and unresolved boundaries.
Write a detailed contract only when it constrains work we can implement and
test. Do not preserve an old design simply because it already has extensive
documentation or tests.
