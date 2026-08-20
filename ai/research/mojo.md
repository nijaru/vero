---
updated: 2026-08-20
summary: Mojo 1.0.0, Kero backend integration, and ABI boundary
status: active
---

# Mojo

Kero begins as a Mojo/MLIR semantic frontend and may remain Mojo-backed as a
stable user-facing language. It owns Kero-specific source, type, ownership,
effect, concurrency, API, and diagnostic facts while reusing Mojo compiler and
library facilities where contracts align. Version-sensitive details must be
rechecked against the official roadmap and changelog before integration
updates.

## Findings

### Current status (August 11, 2026)

- **Latest stable:** 1.0.0, released August 11, 2026
- **Stability:** Mojo has started marking a deliberately small set of standard
  library APIs stable; the whole standard library is not covered by that
  promise yet
- **Compiler source:** open-sourced August 18, 2026 in `modular/modular`
  (Apache 2.0 with LLVM exceptions); a single Bazel command builds the
  compiler from source (`./bazelw run --config=build-mojo KGEN:mojo`).
  The KGEN walkthrough documents the MLIR pipeline: parser emits the LIT
  dialect directly (no traditional AST), LIT → KGEN lowering with lifetime
  checking, pre-elaboration SROA/inlining, `ElaborateGenerators`
  monomorphization, then KGEN/POP → LLVM lowering, plus `kgen-opt` and
  `kgen-translate` dev tools. No opened, versioned embedding contract is
  verified in this repository yet
- **1.0 scope:** high-performance CPU/GPU programming; first-class async,
  dynamic traits, ADTs/pattern matching, and private members remain later
  roadmap work

### Mojo 1.0 changes affecting Kero

| Change | Impact |
|--------|--------|
| Interior origins for strings and collections | Kero's host code that sliced a `String` and reassigned that same owner was rejected by v1. The fix copies the owner before materializing the slice, making the lifetime boundary explicit without changing Kero semantics. |
| List expressions default to `Array` | Kero's mutable host state already declares `List` where it needs append/pop behavior. Kero source adopts the semantic lesson more strictly: every array literal is fixed `[T; N]`; dynamic storage uses `List.from(array)` or `List[T].new()`. Expected type never changes the literal. |
| `Pointer` and `UnsafePointer` unified | Kero currently has no raw-pointer implementation path, so no speculative pointer migration is needed. Future FFI adapters must use v1's explicit unsafe operations and origin contracts. |
| Explicit variable declarations | Kero already uses `var` throughout the host except for one v1 warning in `stage2.mojo`, which is now fixed. |
| Stable-library markers | Kero now pins `mojo==1.0.0` in the project manifest, Kero build manifest, seed/self-host manifests, tests, and the Pixi lockfile. |
| Accelerator APIs moved to `max` | Kero's current path is CPU-oriented and imports no Mojo GPU or `layout` APIs, so this remains a future adapter concern. |

### New features relevant to Kero

- **Conditional conformance to traits** — Kero's `extend X: Y where T: Z` model remains viable.
- **Interior origins** — v1's container-aware lifetime checking strengthens the
  host-side proof that Kero adapters must not expose dangling views.
- **Stable API subset** — Kero can now distinguish a stable Mojo baseline from
  the still-evolving portions of the provider library.

### Semantic lessons for Kero

The transferable v1 lesson is not a Mojo keyword. It is to make cost,
provenance, unsafe obligations, and naming decisions explicit at the default
boundary. Kero should therefore:

- model container element views as interior-provenance values whose validity is
  checked across structural mutation, not merely as borrows of the container
  header;
- make every array literal fixed and non-allocating, and require an explicit
  `List.from`/`List[T].new()` constructor for dynamic ownership;
- keep one canonical name per concept and provide mechanical fix-its when a
  pre-release rule changes;
- put generic constraint explanations, import provenance, API stability, and
  migration support in structured diagnostics/tooling before adding new source
  semantics; and
- keep platform-sized host indices and fixed-width device values distinct at
  the future kernel boundary.

These lessons refine Kero's semantics without making Mojo the language
definition. Kero's typed `Result`/`Optional` model remains preferable for
portable source code to importing Mojo's general exception model; Mojo
`try/catch` remains an adapter concern.

### Mojo's ownership model

Mojo uses three parameter conventions:

```
def process(data):           # immutably borrowed by default
def take(var data):          # takes ownership
def mutate(mut data):        # exclusive mutable access
```

Key properties:
- `imm` is the default — no annotation is needed for the common case
- No lifetime annotations in user-facing syntax (tracked internally via MLIR)
- Call sites are annotation-free: `process(x)` just works
- Value types are cheap to copy; resource types follow move semantics
- `comptime` for compile-time constructs

This is simpler than Rust (no lifetime annotations) and more explicit than GC languages. Kero should aim for a similar ergonomics profile.

Mojo 1.0 unifies `Pointer` and `UnsafePointer`; unsafe operations are now
spelled explicitly (for example, `unsafe_load`, `unsafe_store`, and
`unsafe_free`) and concrete origins are preserved more strictly. Kero compiler
code should stay on safe Mojo values where possible and quarantine raw,
foreign, and Python-pointer operations behind small adapters. Kero's own
`owned` and `mut` source markers remain Kero semantics and must not be inferred
from the host spelling.

### Performance evidence (independent of Modular)

- **ORNL/UTK SC25 poster:** BabelStream, 7-point stencil, miniBUDE, Hartree-Fock — competitive with CUDA/HIP on H100 and MI300A.
- **arXiv 2606.16059:** 20–180× over pure Python on financial AI kernels (Apple Silicon).
- **mojson:** 13 GB/s GPU JSON parsing on MI355X (3.6× cuJSON).
- **CIFAR-mojo:** matching handwritten CUDA for matmul and training.

### Compiler and interop boundary

- Mojo documents C-ABI function effects and exports, C FFI, shared-library and
  object emission, LLVM IR emission, and JSON diagnostics.
- Mojo does not yet document a stable embedding/plugin API or native ABI that
  Kero should make foundational.
- Kero can therefore support useful Mojo interop now through generated C-ABI
  shims and generated Mojo compiled by a pinned toolchain.
- Opening the compiler may enable a direct Kero-IR/MLIR adapter later, but that
  is a measured replacement gate rather than a prerequisite for the frontend.

### Current viability assessment

- Kero grammar, fixtures, semantic schemas, and a standalone Mojo-native
  frontend remain viable against the stable 1.0.0 release without compiler
  source.
- Mojo already provides executable/shared/object/LLVM/assembly outputs, target
  selection, GPU sidecars, debug modes, sanitizers, and JSON diagnostics, so a
  generated-source/process boundary can support the hosted core and an early
  provider-backed beta.
- Deep reuse of Mojo parsing, elaboration, compiler IR, incremental state, and
  source diagnostics remains unknown because no stable opened integration
  surface is available yet. This uncertainty does not block a user-facing
  provider-backed release if Kero adapters keep the public contracts explicit.
- Mojo Phase 2 application-language features such as first-class async, ADTs,
  and pattern matching are not required for the single-threaded stable core;
  indexed arenas and explicit tags remain the planned v0 representation.
- Compiler opening raises expected viability materially only if the source is
  buildable and exposes reusable, versionable boundaries. A source release
  without embedding/extension contracts still helps debugging and mapping but
  leaves generated Mojo as the safest integration.
- Mojo should be treated like a host ecosystem, not merely a temporary backend:
  Kero can remain Mojo-backed while stable, and should pursue native ports or
  direct MLIR only when semantics, performance, bootstrapping, distribution, or
  provider maintenance justify them.

### Recommendation for Kero's initial implementation

**Recommendation, not a measured optimum:** Mojo remains the preferred initial
host and provider platform for the stated Kero goals. It gives the project
executable progress now, preserves a short path to MLIR and heterogeneous
targets, and avoids building a temporary Rust frontend that would later need
replacement. The host should be treated as a pinned
adapter, not as the definition of Kero semantics: Kero-owned facts and
diagnostics are serialized before lowering, generated Mojo is compared with
the seed, and direct MLIR is kept as an independent CPU proof.

The product boundary is user-facing rather than implementation-independent.
Kero can become a complete stable language while its compiler and standard
library remain Mojo-backed, provided ordinary Kero projects do not require
users to write Mojo and Kero-facing APIs preserve their own ownership,
allocation, failure, effect, destruction, transfer, and layout contracts.
Mojo/C/platform providers should therefore be treated as versioned ecosystem
adapters. Self-hosting and Mojo-independent compilation are later strategic
options, not prerequisites for a stable Kero core. For a part-time solo
project, this keeps the first stable scope focused on a narrow CPU-oriented
language and toolchain rather than competing with Mojo on every backend and
runtime component.

Rust remains a credible fallback for a future independent frontend if the Mojo
source opening fails to provide a usable build or integration boundary. It is
not the default interim implementation because the current task is to prove a
Mojo/MLIR-oriented Kero path, and the replacement cost would be real. Zig and
direct C++/MLIR are weaker defaults for this project: the former lacks the
same static ownership baseline and MLIR ecosystem, while the latter expands
the compiler's memory-safety and maintenance burden.

## Applied

- `docs/backend.md` defines a Mojo-native semantic frontend, minimal Kero-owned
  fact boundary, C-ABI shim, self-hosting stages, and direct-MLIR independence.
- Compiler opening gates the concrete integration boundary so Kero does not
  duplicate Mojo IR or couple itself to guessed internals.
- The 1.0.0 migration updated provider pins and lock metadata, fixed the
  interior-origin string-slice cases, and retained the Kero-owned semantic/KIR
  boundary.

## Open Questions

1. Which Kero semantic facts fit existing Mojo compiler representations without
   losing their stronger source contract?
2. What source-map fidelity is available through generated Mojo and JSON
   diagnostics?
3. The compiler source is open; does it expose a supported embedding or
   dialect-extension API with a compatibility policy? Verify by building
   `modular/modular` and auditing the KGEN integration surface.
4. Which managed Kero values deserve generated handle-based Mojo shims beyond
   the fixed-width C ABI?

## Sources

- https://mojolang.org/releases/v1.0.0/
- https://www.modular.com/blog/mojo-open-source
- https://github.com/modular/modular/blob/main/KGEN/docs/MojoCompilerWalkthrough.md
- https://www.modular.com/blog/modular-26-3-mojo-1-0-beta-max-video-gen-and-more
- https://www.modular.com/blog/the-path-to-mojo-1-0
- https://docs.modular.com/mojo/roadmap/
- https://docs.modular.com/mojo/changelog
- https://docs.modular.com/mojo/manual/decorators/export/
- https://docs.modular.com/mojo/cli/build/
- https://mojolang.static.modular.com/
- https://mojolang.org/docs/manual/pointers/
- https://docs.modular.com/stable/mojo/manual/pointers/unsafe-pointers/
- https://arxiv.org/html/2606.16059
- https://sc25.supercomputing.org/proceedings/posters/poster_files/post151s2-file3.pdf
