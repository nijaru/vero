# Sprint 05: Project workflow and provider-backed beta

Goal: ordinary multi-file Kero projects can be checked, built, run, tested,
and formatted through one coherent driver, using Kero-facing APIs backed by
pinned Mojo/platform providers where appropriate. Users should not need to
write Mojo. This sprint turns the hosted general-program core into a
provider-backed beta; it does not require self-hosting or a package registry.

The demo is a clean-checkout Kero project with multiple modules, local/path
provider dependencies, typed filesystem/process behavior, tests, formatting,
and a reproducible native build.

This sprint is staged behind the core-language and canonical-KIR gates. A later
task does not displace unfinished work in an earlier task merely because its
interface can be planned.

### Task 1: Core command model

**Depends on:** executable core-language and KIR slices

**Criteria:** `check`, `build`, `run`, `test`, `fmt`, and `version` share
configuration, diagnostics, exit codes, source selection, target/profile
selection where implemented, and machine-readable messages.

**Technical Notes:** Commands call compiler services rather than shelling into
each other. Human and JSON diagnostics derive from one structured record.
Unsupported commands and options fail explicitly.

### Task 2: Fast semantic checking and diagnostics

**Depends on:** Task 1 and each active semantic gate

**Criteria:** `check` runs the same parser, type, ownership, effect, cleanup,
and source-origin logic used by builds. Correctness errors, conservative
warnings, and non-authoritative hints have stable source spans and codes.

**Technical Notes:** Do not add a separate v0 lint command. Performance hints
must name evidence and a concrete remedy; optimization remains automatic.

### Task 3: Formatter and test runner

**Depends on:** Tasks 1 and 2

**Criteria:** formatting is deterministic, idempotent, and meaning-preserving;
unit, compile-pass, compile-fail, and conformance tests have deterministic
discovery and clear target/backend reporting.

**Technical Notes:** Ordinary assertions and conformance fixtures come first.
Snapshots, property tests, fuzzing, and a dedicated benchmark harness require
demonstrated workloads.

### Task 4: Kero-facing provider contracts

**Depends on:** Tasks 1 and 2 plus the general-program v0 stdlib boundary

**Criteria:** At least one useful provider-backed module (paths/files,
strings/bytes, or process execution) exposes Kero-owned types, ownership,
allocation, failure, blocking, destruction, transfer, and layout contracts;
provider behavior is pinned and tested without leaking Mojo types into portable
Kero APIs.

**Technical Notes:** Start with one concrete adapter. Do not build a generic
provider framework before a real boundary exposes a repeated need.

### Task 5: Project graph and locked builds

**Depends on:** working modules, provider contracts, and a representative
multi-package workload

**Criteria:** manifests, lockfiles, module/package selection, deterministic
dependency resolution, provider/toolchain inputs, cache keys, and `dev`/`release`
profiles support the ordinary core commands. `init`, `new`, `add`, `remove`,
and `update` are added only when their project operations are executable.

**Technical Notes:** Normal commands consume the locked graph automatically.
Provide locked/offline automation modes when dependency acquisition exists; do
not add a separate sync model without separate environment state.

### Task 6: Basic editor integration

**Depends on:** stable-enough batch semantics from Task 2

**Criteria:** diagnostics and the first high-value navigation operations use
the same revisioned semantic engine as batch checking and never publish stale
results.

**Technical Notes:** Batch semantics remain authoritative. Completion, rename,
rich refactors, visualization, and agent-specific queries do not outrank core
language, KIR, backend, or module work.

### Task 7: Later ecosystem workflow

**Depends on:** stable public modules and real distribution/debugging workloads

**Criteria:** documentation, doc tests, publishing, compatibility checking,
safe automated fixes, profiling integration, or other specialized tools are
added one at a time with a demonstrated workflow and maintenance boundary.

**Technical Notes:** Prefer LSP, structured JSON messages, conventional emitted
IR/assembly, backend optimization remarks, and standard profiler/debugger
formats. Do not create facts, expansion, describe, trace, or
lowering-explanation products by default.
