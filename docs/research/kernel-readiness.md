# Kernel readiness validation

Status: research/validation plan. This document does not make the kernel a Kero design target or change `general-program-v0`.

## Purpose

The kernel is one demanding systems workload for Kero. It should answer an empirical question before Kero is considered for the OS's lowest layers:

> Can Kero express and lower the required freestanding, ABI, memory, CPU-control, and debugging operations cleanly without hidden runtime assumptions or extensive backend patching?

The kernel itself is **not waiting for this answer**. As of August 2026 it has selected Mojo as its current implementation vehicle after completing project-specific Mojo K0-K7 readiness evidence and beginning Phase-2 UEFI kernel bring-up. Rust remains its mature fallback/reference.

Kero therefore uses the kernel's existing Mojo evidence as a comparison baseline. This is now a **Kero qualification suite**, not a three-language pre-implementation bakeoff and not a reason to maintain parallel kernels.

The comparison should record source contract, required unsafe surface, emitted code, toolchain friction, diagnostics, backend/runtime dependencies, and any place where Kero can prove stronger semantics or instead requires extra machinery.

## Decision gate

After Kero K0-K7:

- **Kero passes cleanly and offers a material maintenance/safety/clarity advantage:** Kero becomes a credible candidate for increasing portions of future kernel work behind language-neutral boundaries.
- **Kero semantics are sound but tooling remains fragile:** keep the kernel on Mojo/Rust while Kero matures; optionally validate bounded kernel libraries/components through stable C/machine ABIs.
- **Basic correctness requires extensive backend/runtime patching or unclear unsafe semantics:** keep Kero independent and fix the general systems-language problems only when they matter beyond the kernel.

Passing this suite is necessary but not sufficient to migrate an existing kernel. Migration would also need a concrete advantage over the working Mojo path, acceptable compiler/toolchain risk, and a bounded transition plan.

Do not fork or maintain two complete OS implementations.

## Current comparison baseline

The kernel's current Mojo evidence already includes:

- freestanding object generation and explicit linking;
- UEFI/firmware handoff into Mojo code;
- serial/MMIO output;
- low-level address and page-table-shaped storage;
- custom bounded allocation;
- atomics/fences with inspected target lowering;
- per-CPU storage;
- context-switch and interrupt/trap experiments;
- C ABI calls/callbacks;
- x86-64 and AArch64 representative builds;
- generated-code/runtime-reference inspection;
- DWARF/source mapping and reproducibility checks;
- cross-core weak-memory queue stress;
- resource, mapping-transaction, queue and revocation mechanism prototypes.

Kero does not need to reproduce the kernel implementation. It should reproduce enough of these bounded requirements to make the language/toolchain comparison meaningful.

## K0 — freestanding object

Goal: prove that the compiler can emit a bounded freestanding artifact with no hosted dependency.

Required probes:

- compile one function without hosted runtime initialization;
- export a C-compatible entry symbol;
- emit object output;
- link with an explicitly selected linker/linker script;
- use no libc;
- inspect symbols and relocations;
- reject accidental hosted/platform-provider use;
- inspect KIR/MLIR/LLVM/assembly for unexpected runtime calls.

Pass condition: the artifact's dependencies are explainable entirely by the declared target/runtime contract.

## K1 — boot and serial/MMIO

Goal: prove startup-to-observable-output with only explicit low-level facilities.

Required probes:

- UEFI entry or the same bounded firmware-handoff shape used by the kernel baseline;
- static data;
- stack use;
- raw-address construction through audited unsafe code;
- volatile serial/MMIO write;
- terminal trap handler;
- source-level and debugger-visible symbol mapping.

Pass condition: output works without importing hosted console/runtime semantics, and volatile operations survive optimization exactly as specified.

The purpose is not to make firmware APIs part of Kero. A thin language-neutral trampoline is acceptable if the boundary is explicit and reproducible.

## K2 — memory and provenance

Goal: prove that the ownership model remains useful at the point where physical/virtual/raw memory abstractions begin.

Required probes:

- physical-address wrapper distinct from an ordinary pointer;
- page-table record layouts;
- raw pointer construction and arithmetic;
- strict provenance-preserving pointer operations;
- explicit address exposure/reconstruction path for unavoidable integer-address interfaces;
- MMIO wrapper;
- custom bump allocator;
- `MaybeUninit`/initialization-state handling;
- zero hidden allocation;
- safe view reconstruction from one audited raw/FFI boundary;
- optimizer checks that noalias/provenance facts are not unsafely strengthened or discarded.

Pass condition: safe wrappers can re-establish useful Kero ownership/view contracts without pretending that an integer address is automatically a valid pointer.

See `raw-pointer-provenance.md`.

## K3 — CPU control and critical contexts

Goal: prove architecture-sensitive synchronization and privileged control.

Required probes:

- atomics for relaxed/acquire/release/acq_rel/seq_cst where supported;
- compare/exchange and fetch operations;
- fences;
- per-CPU storage abstraction;
- context-switch assembly/intrinsics;
- trap/interrupt entry and return;
- interrupt-disabled or scheduler-critical helper that is statically `@no_alloc`;
- research fixture for a future transitive no-trap contract, without committing syntax;
- x86-64 and AArch64 lowering inspection.

Pass condition: generated instructions and barriers match the declared memory-order contract and critical-path guarantees are compiler-verifiable rather than comments.

## K4 — C ABI and foreign ownership

Goal: prove the stable language-neutral boundary needed for bootstrapping and ecosystem reuse.

Required probes:

- Kero -> C call;
- C -> Kero export;
- fixed-width integer and pointer ABI;
- C-layout structs and alignment;
- callbacks/function pointers;
- opaque handle wrapper;
- FFI out-pointer through initialization-state storage;
- explicit foreign retention/ownership assumption;
- no-unwind boundary;
- static C library linkage.

Pass condition: source/API tooling can distinguish ordinary Kero compatibility from stable C ABI compatibility, and no Kero-only representation leaks accidentally.

## K5 — architecture parity

Run K0-K4 on at least:

- x86-64;
- AArch64.

Do not treat success on one LLVM target as evidence that the source/runtime contract is portable.

Compare:

- layout/alignment;
- atomic lowering;
- calling convention;
- stack/frame behavior;
- relocation/code-model assumptions;
- privileged-instruction wrappers;
- diagnostics for unsupported target features.

## K6 — optimization correctness

Goal: prove that optimization does not invalidate low-level semantics.

Inspect KIR, MLIR/LLVM IR, object metadata, and assembly for:

- volatile preservation;
- no accidental allocation;
- no unexpected runtime calls;
- correct atomic lowering;
- correct ABI and symbol visibility;
- correct stack/frame behavior;
- bounds checks removed only when proved redundant;
- pointer transformations compatible with Kero provenance rules;
- `@no_alloc` preserved transitively;
- future no-trap facts preserved if/when stabilized.

Every systems primitive needs a negative test whose unsafe optimization would be detectable.

## K7 — debugging and failure diagnosis

Goal: prove the toolchain is usable when the program cannot rely on a hosted runtime.

Require:

- DWARF/source maps;
- GDB and/or LLDB visibility;
- source-to-disassembly mapping;
- symbolization path for trap addresses;
- deterministic emitted symbol names where the build contract promises them;
- useful diagnostics when the freestanding target requests an unavailable provider/runtime feature.

A language that can emit correct code but cannot be debugged at this layer is not kernel-ready.

## Comparison report

For each probe, record at least:

| Dimension | Kero | Current kernel Mojo baseline | Rust reference |
|---|---|---|---|
| Safe source annotations | | | |
| Unsafe operations | | | |
| Runtime symbols/dependencies | | | |
| Toolchain patches/workarounds | | | |
| Generated IR/assembly quality | | | |
| Diagnostics | | | |
| Reproducibility | | | |

Do not require exact source or implementation symmetry. Compare the properties that matter for a real privileged systems workload.

## Relationship to general-v0

K0-K7 must not block the current usable-language milestone unless a probe exposes a flaw in a load-bearing general semantic rule.

In particular, do not pull these features into general-v0 merely because the kernel needs them:

- atomics;
- public FFI;
- custom allocator selection;
- inline assembly;
- linker/section control;
- interrupt ABI;
- multiple CPU targets.

General-v0 should continue to mature while the systems probes narrow uncertainty in parallel.

## What kernel work may legitimately teach Kero

Promote a finding into language design only when it generalizes to other low-level systems software. Likely examples include:

- raw-pointer provenance rules;
- explicit initialization state;
- stable ABI/layout contracts;
- transitive no-allocation/no-trap guarantees;
- address-space-aware typed libraries;
- diagnostics for forbidden runtime/provider dependencies;
- architecture-correct atomics and volatile semantics.

Do **not** encode kernel objects such as tasks, page tables, IRQs, resource handles, IOMMU domains, or scheduler concepts as language semantics merely because the kernel uses them.

## Exit artifact

When Kero K0-K7 are executable, produce one short decision report containing:

1. pass/fail status per probe and target;
2. remaining compiler/runtime patches;
3. unsoundness or semantic ambiguity found;
4. generated-code regressions or advantages relative to the current Mojo kernel baseline where material;
5. debugging/tooling gaps;
6. maintenance/toolchain risk;
7. recommendation: keep Kero as validation-only, use it for bounded kernel components, or evaluate a larger migration.

That report, not optimism about eventual language capability, should trigger any kernel-language reconsideration.