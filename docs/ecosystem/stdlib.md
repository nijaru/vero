# Standard library scope

Kero should be batteries-included for ordinary systems work, but the standard
library must not become a second language, a framework catalog, or a hidden
runtime. This document sets the scope baseline; individual APIs still need
workload examples, ownership/effect contracts, portability review, and
executable tests before stabilization.

## Goals

The first-party library should make these tasks straightforward without
requiring a large dependency graph:

- command-line programs and services;
- files, paths, processes, environment, and platform configuration;
- text, Unicode, bytes, binary formats, and common serialization;
- collections, algorithms, math, time, randomness, and statistics basics;
- synchronous and asynchronous I/O, channels, synchronization, and timers;
- networking and common protocol building blocks;
- tests, benchmarks, documentation examples, diagnostics, and profiling;
- portable CPU work plus explicit SIMD/device extensions as those language
  domains become executable.

The standard library should have one obvious portable API for common tasks,
with explicit platform modules when the semantics or facility really differs.
It should feel closer to Go's cohesive everyday coverage than to a collection
of unrelated framework packages, while retaining Kero's ownership and effect
contracts.

## General-program v0 boundary

The first usable v0 does not promise the full inventory below. Its required
stdlib kernel is the prelude, `Result`/`Optional`, strings and bytes, owned
collections and views, sorting/searching, paths, synchronous console and
filesystem adapters, source-aware diagnostics, and test support. These APIs
must be usable by the Kero compiler, formatter, source indexer, and conformance
runner.

Async executors, tasks, channels, synchronization, networking/TLS, and GPU/SIMD
remain post-v0 platform work. Child-process execution belongs to the
provider-backed synchronous v0 kernel with explicit arguments, environment,
working directory, streams, exit status, and typed failure. Large
serialization or framework surfaces remain later library work. A provider may
implement an early experiment, but it does not become part of the Kero language
or stable stdlib contract until ownership, dependency/provider, portability,
and KIR lowering rules are executable. Later concurrency APIs additionally need
blocking and suspension contracts.

### Provider-backed implementation policy

Kero's standard library is first-party at the API and semantic-contract level,
not necessarily at the implementation level. The initial implementation may
use Mojo, C, MLIR/LLVM, operating-system facilities, and mature platform
libraries behind Kero-owned adapters. Ordinary Kero source should import Kero
modules and use Kero types; it should not need to know which provider supplies
the implementation.

A provider adapter must make the following behavior explicit before exposing a
facility as portable Kero library surface:

- ownership, copying, borrowing, views, and destruction;
- runtime allocation and verified `@no_alloc` behavior;
- typed failure, trap behavior, and host-exception/status translation;
- explicit dependency and unsafe/provider obligations; and
- observable layout guarantees.

Later concurrency, custom-allocation, public-FFI, and hardware profiles add
their own blocking, suspension, transfer, synchronization, provenance, and ABI
requirements.

A later public-interop profile may expose direct Mojo APIs through explicit
provider/foreign modules for code that accepts their contracts. General-v0
uses only Kero-facing adapters. Later interop imports are not automatically
portable Kero APIs and do not silently inherit Kero's safety or effect
contracts. This permits useful ecosystem participation without making Mojo
semantics the definition of Kero.

A Kero-native implementation is justified by semantic requirements, measured
performance, bootstrapping, distribution, or provider maintenance—not by a
rule that every standard-library module must be rewritten before a stable core
release. Self-hosting and a Mojo-independent backend are likewise not
prerequisites for a provider-backed stable standard library.

## Layers

### Prelude and compiler foundation

The prelude stays small and stable. It contains primitive types, `Optional`/
`Result`, `Never`, core protocols, ranges, `String`/`Str`/`Rune`/`Byte`,
`Span`, `List`, fixed arrays, `Box`, and the basic runtime-allocation and
destruction contracts. Array literals are always fixed; lists use explicit
constructors.

The compiler-support subset is larger than the prelude but narrower than the
full standard library. It must provide deterministic strings/bytes, indexed
collections, sorted maps, path normalization, file reading/writing, process
requests and responses, diagnostics serialization, and the minimal package
graph needed by the compiler. It must not require networking, a general async
executor, a GUI, a database, or a domain framework in order to bootstrap Kero.

### Portable everyday library

These are first-party batteries rather than optional ecosystem packages:

| Area | Baseline scope |
|---|---|
| Collections | `List`, maps, ordered maps, sets, queues, heaps, sorting, searching, views, and checked/value-level iteration |
| Text and bytes | UTF-8 strings/views, Unicode scalar data, byte buffers, codecs, binary readers/writers, base16/base64, and escaping |
| I/O and OS | `io`, `fs`, paths, environment, standard streams, files, directories, permissions, and explicit platform adapters |
| Processes | child-process execution with explicit arguments, environment, working directory, streams, exit status, and cancellation behavior |
| Time and randomness | monotonic and wall clocks, durations, time zones through data packages, seeded randomness, and OS randomness |
| Errors and diagnostics | typed standard errors, source-aware formatting, status conversion, and context that does not erase the underlying error |
| Concurrency | executor-facing tasks, timers, channels, mutexes, atomics, cancellation, and structured task utilities |
| Encoding | JSON, CSV, common binary primitives, and explicit codec protocols; no reflection-based serialization requirement |
| Networking | sockets, DNS, TLS adapters, HTTP client/server primitives, and common framing utilities; no web framework in `std` |
| Math | scalar math, numerics basics, statistics basics, and portable algorithms; explicit SIMD and accelerator layers remain separate |
| Testing | unit tests, async/fallible tests, benchmarks, doc tests, snapshots, and later property/fuzz adapters |

The eventual service promise is intentionally narrower than the module
inventory: static generic handlers, explicit task functions, and explicit
state-machine or enum dispatch are supported first. Heterogeneous stored async
handlers, router registries, and callback-erasure across task boundaries remain
evidence-gated until Kero specifies an owning async-callable wrapper with
explicit task storage, cancellation, dependency capture, `Send`, and teardown
semantics. This keeps HTTP and socket primitives viable without promising a
framework registry that the language's v0 callable model cannot check.

The exact module names remain subject to package-path review, but the boundary
between these areas should be stable and discoverable. Common functionality
belongs in `std`; specialized databases, cloud SDKs, web frameworks, GUI
toolkits, large ML frameworks, and application policy belong in external
packages or platform distributions.

### Platform and domain extensions

Platform modules may expose OS handles, device contexts, SIMD, GPU kernels,
accelerator runtimes, TLS implementations, file watchers, GUI integration,
or specialized hardware. They must make target, allocation, blocking,
suspension, address-space, and unsafe requirements explicit. Portable code
must not acquire different source semantics merely because a platform module is
available.

Mojo/MAX, MLIR, CUDA, Metal, ROCm, and vendor libraries are implementation or
interop providers, not the definition of the portable standard-library API.
Where a provider is optional, `std` exposes a checked Kero-facing adapter or
an ordinary typed dependency interface and keeps the provider-specific module
separate.

## Implementation strategy

The first implementation should be Mojo-backed wherever that shortens the
path to a useful, tested library. This is an implementation choice, not a
requirement that Kero programs depend on Mojo forever. The boundary has three
layers:

1. **Bootstrap providers.** The compiler and early `std` may use the pinned
   Mojo standard library, C/POSIX, operating-system facilities, and mature
   platform libraries for strings, collections, files, processes, scheduling,
   and target support. Mojo/MLIR is also the preferred early path for compiler
   and accelerator work.
2. **Kero-owned adapters and contracts.** Kero defines the public names,
   layouts where observable, ownership and view provenance,
   `Result`/`Optional`, runtime allocation and `@no_alloc`, explicit dependency
   types, unsafe/provider effects, error behavior, and source diagnostics.
   Later profiles add blocking/async and public ABI descriptors. Provider types do not
   leak through portable Kero APIs. A Mojo-backed implementation must wrap or
   translate provider values at this edge.
3. **Native Kero implementations.** When semantic requirements, measured hot
   paths, bootstrapping, distribution, or provider maintenance justify it,
   semantic cores and selected performance-sensitive modules can move into Kero.
   Mature MLIR/LLVM, operating-system, linker, and hardware facilities remain
   providers. This work may begin before full self-hosting or direct-MLIR
   independence; neither is a prerequisite for a stable provider-backed core.

### Reuse and porting policy

Use the smallest correct implementation source for each module:

- **Reuse directly** when a Mojo, C, or platform facility already satisfies a
  Kero contract. Hide it behind a checked adapter and keep its version and
  assumptions in the adapter manifest.
- **Wrap** OS, networking, TLS, crypto, hardware, and MLIR facilities. These
  domains need platform expertise, audited implementations, or mature runtime
  behavior that Kero should not reimplement merely for independence.
- **Port algorithms and tests** from Go, Rust, and other languages when they
  provide useful behavior or edge-case coverage. Porting requires a compatible
  license/provenance record and a fresh Kero contract review; it does not copy
  their public APIs or semantic assumptions.
- **Keep Kero contract tests authoritative.** Provider tests can supplement
  them, but they cannot establish Kero ownership, aliasing, error, effect, or
  determinism guarantees by themselves. Differential tests are useful when a
  provider and a Kero-native implementation coexist.

Do not import Rust lifetimes or `unsafe` conventions, Go's garbage-collector,
`nil`, or context conventions, or Mojo pointer/origin behavior into Kero by
analogy. Borrowing, destruction, task structure, allocation, and failure
semantics must remain Kero facts even when the first implementation is a
translation or wrapper.

The compiler-support subset is the strongest early case for this policy: it
may call Mojo host helpers directly behind compiler-private adapters, while
the serialized Kero facts, diagnostics, and source origins stay independent
of Mojo values. This lets us delay native ports until profiling and self-host
feedback identify work that actually benefits from them.

## Semantic and quality rules

Every standard-library API follows the language contracts:

- ownership transfer, borrowing, view provenance, and destruction are explicit;
- allocation and unsafe/provider behavior are declared or appear in compiler
  summaries; dependencies are ordinary parameters; later profiles add their
  own async/blocking facts;
- ordinary failures use typed `Result`/`Optional` values;
- traps are reserved for violated programmer or backend invariants;
- no API silently introduces GC, hidden reference counting, hidden allocation,
  detached tasks, or runtime type reflection;
- C ABI and platform handles cross through explicit wrappers and stable
  descriptors rather than managed values;
- implementations are deterministic and portable where the API claims to be;
- crypto primitives and TLS rely on audited implementations or platform
  providers rather than new cryptographic inventions in Kero.

The standard library may use audited unsafe internals, but each safe wrapper
must restore Kero's initialization, alias, ownership, allocation, and failure
invariants. Later profiles add thread-safety, custom-allocation, or ABI
invariants. The wrapper boundary remains visible in source and
machine-readable API metadata.

## Delivery order

1. **Bootstrap foundation:** prelude, strings/bytes, collections, diagnostics,
   paths, file I/O, process adapters, deterministic maps, and serialization
   needed by the compiler and package graph.
2. **Everyday systems:** filesystem, environment, time, randomness, errors,
   synchronization, atomics, channels, timers, and the basic async runtime.
3. **Interoperability:** sockets, DNS, TLS, HTTP primitives, common codecs,
   C/Mojo shims, and platform handle wrappers.
4. **Developer experience:** test/benchmark/doc infrastructure, snapshots,
   profiling and allocation reports, and property/fuzz adapters.
5. **Performance domains:** SIMD, bulk-parallel collections, device buffers,
   kernels, and accelerator adapters after their source contracts and lowering
   explanations are stable.

Each tier should ship with representative workloads, negative/ownership/effect
tests, source-mapped diagnostics, and at least one backend-preservation case.
The compiler can use a smaller bootstrap subset while the full library grows;
that distinction must remain explicit in the bootstrap manifest.

## Versioning and ownership

The first-party standard library is versioned and compatibility-tested with the
compiler, but its API release is distinct from the language edition. A toolchain
pins a compatible `std` version in the package graph. Public Kero contracts and
source compatibility are checked independently from native layout, Mojo
compiler versions, and optional platform implementations.

The library is Kero-owned at the API and semantic-contract level. Its initial
implementation may use Mojo, C, MLIR, or platform libraries behind adapters.
Self-hosting and direct MLIR may later reduce the Mojo dependency for ordinary
portable builds, but they are not prerequisites for a stable provider-backed
library. Kero should continue to rely on mature operating-system, linker, LLVM,
and hardware libraries rather than reimplementing them without evidence.

## Open design gates

- Which standard-library views and borrowing combinators are compiler-known,
  and which can safely become user-defined without lifetime syntax?
- Which networking and TLS APIs can preserve cancellation, blocking, ownership,
  and no-unwind contracts across platforms?
- Which serialization derives are useful without runtime reflection or hidden
  allocation?
- Which math, SIMD, and device operations deserve language-level support versus
  ordinary libraries?
- What subset is sufficient for the self-hosting compiler without creating a
  bootstrap cycle through the full runtime?
