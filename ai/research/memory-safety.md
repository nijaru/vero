---
updated: 2026-07-21
summary: Current memory-safety tradeoffs in Rust, Zig, Fil-C, Mojo, and BAML
status: active
---

# Memory Safety and Agent-Friendly Language Design

## Findings

### No existing model is ideal across all goals

Rust gives the strongest zero-cost static baseline of the compared systems
languages, but the guarantee is for safe Rust. Raw pointers, unsafe calls,
unsafe traits, unsafe extern declarations, and unsafe attributes create
programmer-held obligations. The Rust Reference also says its aliasing rules
are not fully determined and that the undefined-behavior list is not a formal
complete model. Recent Rust discussion is therefore focused on making unsafe
contracts and reviews more actionable, not on pretending that the `unsafe`
keyword proves correctness.

Zig makes safety checks visible and useful during development. Its checked
operations can panic at runtime, slices are bounded, and `ReleaseSafe` is a
reproducible checked profile. However, `ReleaseFast` and `ReleaseSmall` disable
safety checks; unchecked illegal behavior can then have arbitrary consequences.
Zig also exposes pointer arithmetic and casts without an ownership or borrow
system. This is excellent control and C interoperability, but it is not a
static memory-safety solution.

Fil-C takes the opposite compatibility-first route. It transforms C/C++ at
LLVM level so pointers carry invisible capabilities, checks every relevant
access, and uses a concurrent garbage collector so freed-object pointers can
be invalidated. This provides unusually broad dynamic coverage for existing
C/C++ programs, including code that cannot be ported to a borrow checker. It
costs runtime machinery and panic-time detection, and comprehensive safety
requires the whole linked userland to use Fil-C; ordinary C interoperability
is intentionally not a supported safety boundary.

Mojo combines ownership, mutable/immutable references, and compiler-tracked
origins with MLIR-native lowering. Its safe `Pointer`, `OwnedPointer`, and
`ArcPointer` types are distinct from `UnsafePointer`. `UnsafePointer` can point
to uninitialized memory, has no bounds checks, and requires manual lifetime and
deallocation discipline. Origins improve static lifetime reasoning, but they
do not make raw pointer, foreign, or Python-pointer operations safe.

BAML is not a memory-safety competitor; it is an agent-oriented DSL. Its
useful language-design evidence is ergonomic: invent little, make invalid
states unrepresentable, trace nondeterminism, leave one obvious way, and keep
edits local. Its runtime type validation, reflection, and green-thread model
solve a different problem from Kero's predictable native execution.

### Historical pre-general-v0 contract

The following July baseline is preserved as research history. It is not the
current source profile: it included lexical allocation regions, allocator
provenance, `Shared`/`Weak`, structured concurrency, and broader FFI/provider
forms that the 2026-08-11 language-first resolution deferred.

Kero's durable safety goals remain affine ownership with deterministic
destruction, shared borrow by default, explicit `mut`/`owned` transfer,
invisible inferred lifetimes, checked indexing, safe views, and unsafe/FFI
contracts that never disable ordinary initialization, move, borrow, or type
checking.

### Current general-v0 safety contract (2026-08-11)

General-program v0 specifies one portable, single-threaded CPU profile:

- affine ownership with `Drop` and unconditional `defer`, with no tracing GC or
  implicit reference counting;
- shared borrow by default, explicit exclusive `mut`, ownership-taking
  parameters, and `consume`, with no user lifetime syntax;
- fixed array literals and explicit owning list/box constructors, backed by the
  runtime allocation policy and checked by verified `@no_alloc` summaries;
- owning stored fields and enum payloads, compiler-known safe views, and no
  user-visible regions, allocator providers, capability lookup, async/tasks,
  `Shared`/`Weak`, dynamic dispatch, or public FFI/provider syntax; and
- safe operations whose memory-safety meaning is unchanged across debug,
  release, and CPU profiles. Unsafe/provider adapters remain separate and must
  preserve Kero's ownership, layout, failure, and origin contracts.

The contract is coherent at the design level but remains less proven than
production ecosystems: the static checker, canonical KIR execution paths,
backend preservation, and unsafe/provider adapters still need executable
implementation and adversarial tests.

### Kero decision: safety must not be an optimization profile toggle

Safe Kero has one memory-safety meaning in debug, release, CPU, and accelerator
profiles. A backend may remove a bounds check only after proving the access
safe; it may not turn a safe operation into unchecked behavior because a
release profile was selected. Any future unchecked operation or foreign
assumption remains explicitly unsafe and appears in diagnostics and lowering
explanations. A hardened profile may add runtime checks, but it cannot weaken
the safe profile or turn unsafe code into a static proof.

This preserves Zig's useful checked-development workflow without inheriting
its release-mode footgun. It also keeps Fil-C-style dynamic hardening as a
possible testing/backend adapter rather than making a garbage collector and
fat capability pointers part of Kero's ordinary cost model.

### Kero decision: make unsafe obligations local and inspectable

The Rust discourse reinforces Kero's existing rule that `unsafe:` enables only
an enumerated set of operations and never disables normal checking. The
implementation must additionally keep unsafe spans small, require a
machine-readable obligation record for each raw/foreign/layout operation, and
carry that obligation through safe wrappers until the wrapper re-establishes
Kero invariants. A safe wrapper is accepted because it proves a contract, not
because it merely hides an unsafe call.

### Kero decision: Mojo is the right initial host, with a hard seam

For the initial compiler, Mojo is the best fit among practical options because
it supplies a current executable toolchain, ownership-oriented values, open
standard-library source, compile-time specialization, Python/C interop, and
the MLIR-first path needed for CPU/GPU/accelerator lowering. A Rust frontend
would offer a more mature static-analysis ecosystem, but it would still need a
separate MLIR integration and would create a frontend rewrite when Kero
becomes self-hosting. Zig would reduce host complexity but gives up the static
ownership baseline and has no comparable native MLIR toolchain.

The seam is mandatory: Kero facts, diagnostics, origins, effects, and
ownership remain Kero-owned; generated Mojo and the pinned Mojo runtime are a
host adapter. Mojo compiler-private APIs remain deferred until an actual
source release exposes buildable and versionable boundaries. After Kero can
compile its own frontend, Mojo becomes an optional backend/library provider;
the direct MLIR CPU path remains the independence proof.

### BoundaryML influence: adopt principles, not semantics

BAML's current overview provides several good requirements for Kero tooling:

- compiler-backed structural inspection should be available to agents, not
  only through an interactive IDE;
- one canonical command should expose a function/module's signature,
  dependencies, references, effects, and source origins;
- deterministic traces and replay should make nondeterministic or concurrent
  behavior inspectable; and
- local edits, stable diagnostics, and a small number of canonical forms are
  more useful than a large menu of equivalent syntax.

Kero already has stable diagnostic codes, source-origin facts, canonical
  lowering explanations, deterministic package identity, and an explicit
  structured-concurrency model. A later tooling slice can add an agent-facing
  `describe`/dependency view and trace/replay reports. It should not add
  implicit async propagation, runtime type erasure, reflection-based `eval`,
  or a dynamic `any` escape hatch merely to resemble BAML.

## Applied

- The memory specification now treats safe/release behavior as one invariant;
  runtime hardening is additive and evidence-gated.
- The 2026-08-11 language-first resolution made the general-v0 safety surface
  single-threaded and portable: runtime-backed allocation, explicit typed
  dependencies, fixed arrays, owning stored fields, `Drop`/`defer`, and
  verified `@no_alloc`; source regions, allocator providers, capability
  lookup, `errdefer`, async/concurrency, shared ownership, and public FFI are
  later domains.
- The ordinary ownership path remains normative: local borrows end at last use,
  `Copy` values copy while affine values require `consume`, and unsafe/provider
  adapters cannot weaken normal checking.
- The backend plan keeps Mojo as the initial host adapter, isolates unsafe
  Mojo/FFI operations, and preserves the direct-MLIR independence gate.
- The tooling plan treats agent-oriented structural inspection as a future
  compiler-backed surface rather than a language feature.

## Review status

The 2026-08-11 language-first pass closes the general-v0 design boundary; it
does not claim implementation or safety-proof completion. The safety claim
still needs executable pressure tests for aggregate view provenance, backend
preservation, and unsafe/provider adapters. Safe Kero is defined relative to
checked Kero code plus audited adapters; arbitrary imported code remains
outside the guarantee. Future unchecked device access must carry an unsafe
marker or a compiler-checked launch proof. Richer regions, concurrency, shared
ownership, and hardware safety remain later evidence-gated research.

## Open Questions

1. Which unsafe operations can the first Kero backend instrument in a
   hardened profile without changing ABI or source semantics?
2. Can the opened Mojo compiler expose a stable dialect/embedding boundary, or
   should Kero's direct MLIR adapter become the primary production path sooner?
3. Which Kero-owned obligation records and source-origin mappings are needed
   to audit FFI wrappers mechanically?
4. What trace format best covers cancellation, allocation provenance, and
   backend lowering without making nondeterministic scheduling semantic?

## Sources

- [Rust Reference: unsafety](https://doc.rust-lang.org/stable/reference/unsafety.html)
- [Rust Reference: behavior considered undefined](https://doc.rust-lang.org/stable/reference/behavior-considered-undefined.html)
- [Rust Reference: unsafe keyword](https://doc.rust-lang.org/stable/reference/unsafe-keyword.html)
- [Rust Internals: draft Rust Safety Standard](https://internals.rust-lang.org/t/pre-rfc-rust-safety-standard/23963)
- [Zig language reference: pointers](https://ziglang.org/documentation/master/#Pointers)
- [Zig language reference: illegal behavior and safety profiles](https://ziglang.org/documentation/master/#Illegal-Behavior)
- [Fil-C overview](https://fil-c.org/)
- [Fil-C compiler and LLVM transformation](https://fil-c.org/compiler)
- [Fil-C capability model](https://fil-c.org/invisicaps)
- [Fil-C runtime boundary](https://fil-c.org/runtime)
- [Mojo ownership](https://docs.modular.com/mojo/manual/values/ownership/)
- [Mojo safe pointers](https://mojolang.org/docs/manual/pointers/)
- [Mojo unsafe pointers](https://docs.modular.com/stable/mojo/manual/pointers/unsafe-pointers/)
- [Mojo manual and MLIR design](https://docs.modular.com/mojo/manual/)
- [Mojo open-source/compiler status](https://mojolang.static.modular.com/)
- [BoundaryML design and tooling overview](https://boundaryml.com/explore)
