# Sprint 07: Implementation independence (post-stable-core)

Goal: reduce Kero's implementation dependence on Mojo after the provider-backed
stable CPU core is useful and maintained. Self-hosting and direct MLIR are
strategic independence milestones, not prerequisites for general-program v0,
the provider-backed beta, or a stable user-facing core.

The demo is a reproducible stage-2/stage-3 compiler comparison plus a direct
MLIR CPU build from canonical KIR. The normal Mojo-backed Kero path remains a
supported provider and must not lose source semantics or hardware capability.

### Task 1: Freeze the seed and reproducibility policy

**Depends on:** Stable-core release and provider/toolchain compatibility policy

**Criteria:** Archive source, compiler binary provenance, Mojo toolchain,
dependencies, targets, build commands, hashes, and the exact stage-2/stage-3
comparison policy.

**Technical Notes:** Reproducibility may normalize documented nondeterministic
object metadata, but semantic/compiler artifacts must be byte deterministic.

### Task 2: Make the compiler workload expressible in Kero

**Depends on:** Task 1

**Criteria:** Kero stdlib/compiler APIs cover source IO, arenas, interning,
collections, diagnostics, deterministic maps, process execution, and package
graphs without Mojo-only source features.

**Technical Notes:** Add general language features only when the compiler and
other representative workloads demonstrate the same missing abstraction.

### Task 3: Port the frontend and semantic passes to Kero

**Depends on:** Task 2

**Criteria:** Kero source implements syntax through semantic elaboration and
passes the same conformance manifest as the Mojo-hosted seed.

**Technical Notes:** Port by stable pass boundary, not file-for-file
translation. Preserve IDs, diagnostics, caches, and origin behavior.

### Task 4: Verify stage-2 and stage-3 bootstrap

**Depends on:** Task 3

**Criteria:** The archived seed builds stage 2; stage 2 builds stage 3; outputs
meet the declared comparison policy; both compilers pass all required fixtures.

**Technical Notes:** A parser written in Kero is not self-hosting. The complete
build graph, compiler executable, and standard library participate.

### Task 5: Promote the direct MLIR CPU path

**Depends on:** Stable-core backend contract and Task 2

**Criteria:** Extend the existing direct MLIR evidence from the scalar subset to
one stable-core workload through a stable MLIR boundary, link, run, preserve
Kero origins/facts, and never invoke the Mojo compiler.

**Technical Notes:** Start through a stable C API or deterministic external
tool protocol. Do not replace MLIR/LLVM or prematurely target accelerators.

### Task 6: Prove backend parity and retain Mojo ecosystem access

**Depends on:** Tasks 4 and 5

**Criteria:** Direct-MLIR and Mojo/provider backends pass the shared
semantic/lowering suite for the capabilities they claim; Kero can select the
independent path where supported while Mojo remains available for supported
packages, accelerators, kernels, and hardware without changing source
semantics.

**Technical Notes:** Differences must be declared target/backend capabilities
or performance, never silent ownership, numerical, ABI, or error behavior. A
successful direct-MLIR path does not require removing the Mojo provider.
