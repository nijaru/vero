# Roadmap

Status: CPU-first development sequence, not a promise to deliver every future
feature. The old compiler, corpus, and provider-backed-release plans are
superseded; there is no alternate `general-v0` dialect to preserve.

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
- owned bytes, bounded slices, and a growable collection; text validation must
  become a distinct contract when a workload actually needs text;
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

## 2. Extend from demonstrated composition gaps

Add generics, callbacks/closures, borrowed aggregates/iterators, richer
containers, and explicit shared ownership as concrete programs need them.
Exercise their interaction with views, mutation, error returns, and destruction
before declaring the contracts complete. Do not introduce compiler-only view
privileges that user abstractions can never express.

Keep each addition vertical: source contract, checking, diagnostic, checked
representation, execution, and a meaningful regression case. No second
source-scanning executor.

Broaden CPU qualification from the exercised routes, and add a narrow ABI
import/export only when ordinary embedding needs justify it. Header generation,
callback retention, allocator pairing, and foreign failure translation are
separate work from scalar ABI shape. Direct Mojo integration is not a milestone.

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
