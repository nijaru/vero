# Sprint 06: Stable provider-backed CPU core

Goal: turn the provider-backed beta into a deliberately narrow, maintainable
stable core. Kero users can build ordinary multi-file CPU programs through the
Kero toolchain without writing Mojo, while Kero's source, API, diagnostic,
ownership, failure, provider, and compatibility contracts are frozen only
within the exercised boundary.

The demo is a clean-checkout project corpus that builds, tests, formats, and
runs on the declared CPU target with pinned providers and reproducible release
artifacts. It includes at least one compiler/tooling workload and one ordinary
command-line/data-processing workload.

### Task 1: Freeze the stable-core capability boundary

**Depends on:** Sprint 05 and the general-program v0 workload corpus

**Criteria:** The supported language, standard-library modules, provider
adapters, target, backend capabilities, diagnostic categories, and package
operations are listed as stable-core promises or explicit non-goals. No
unimplemented eventual feature is implied by the release documentation.

**Technical Notes:** Keep async, networking, GPU language features, broad
cross-target support, package publication, and stable native ABI outside this
release unless a completed workload proves they belong.

### Task 2: Provider and toolchain compatibility contract

**Depends on:** Task 1 and the concrete provider adapter

**Criteria:** Provider/backend/toolchain versions are pinned as build inputs;
Kero source meaning cannot change when those inputs change within the supported
compatibility range; Kero-facing ownership, failure, allocation, effect,
destruction, transfer, source, and layout contracts have machine-checkable
regressions.

**Technical Notes:** Provider implementation may change behind an adapter. Do
not promise compatibility for unqualified Mojo objects or ordinary native Kero
layout.

### Task 3: Clean-checkout and locked release workflow

**Depends on:** Task 2 and project graph implementation

**Criteria:** A clean checkout can resolve the locked graph, build with declared
provider/toolchain inputs, run tests, format sources, and produce reproducible
artifacts on the declared target. Locked/offline behavior and failure modes are
explicit.

**Technical Notes:** A package registry is not required. Local/path
dependencies and a repository-owned provider are sufficient for this gate.

### Task 4: Compatibility and diagnostic release corpus

**Depends on:** Tasks 1–3 and complexity review

**Criteria:** Public Kero API fingerprints, source compatibility reports,
stable diagnostics, migration policy, and whole-program regression workloads
are checked before release. Interpreter/provider/native outcomes agree where
the selected backend claims support.

**Technical Notes:** Separate Kero source compatibility from C ABI and provider
compatibility. Passing the scalar preview is not stable-core evidence.

### Task 5: Stable-core review and release decision

**Depends on:** Task 4

**Criteria:** The release review can state exactly what Kero 1.0/core supports,
what it does not support, how providers are versioned, and how a user reports a
regression. The release gate passes without requiring self-hosting or direct
MLIR independence.

**Technical Notes:** Stability means a coherent maintained boundary, not that
the eventual Kero language is complete. Later platform and implementation-
independence work must have separate gates.
