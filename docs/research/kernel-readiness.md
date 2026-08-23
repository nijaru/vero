# Kernel readiness validation

Status: research/validation plan. This document does not make the kernel a Kero design target or change `general-program-v0`.

## Purpose

The kernel is one demanding systems workload for Kero. It should answer an empirical question before the OS commits to Kero at its lowest layers:

> Can Kero express and lower the required freestanding, ABI, memory, CPU-control, and debugging operations cleanly without hidden runtime assumptions or extensive backend patching?

The answer should come from a small reproducible probe suite, not from building and maintaining multiple complete kernels.

Run the same bounded suite in Kero, Rust, and current Mojo where practical. Compare source contract, required unsafe surface, emitted code, toolchain friction, diagnostics, and backend/runtime dependencies.

## Decision gate

After K0-K7:

- **Kero passes cleanly:** use Kero for increasing portions of the real kernel, retaining only unavoidable startup/assembly and narrow compatibility code.
- **Kero semantics are sound but tooling remains fragile:** use a tiny Rust or C substrate behind a stable C/Kero ABI and migrate downward as Kero matures.
- **Basic correctness requires extensive backend/runtime patching:** bootstrap more low-level kernel code in Rust while Kero continues independently.

Do not fork two full OS implementations.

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
- inspect LLVM IR/assembly for unexpected runtime calls.

Pass condition: the artifact's dependencies are explainable entirely by the declared target/runtime contract.

## K1 — boot and serial/MMIO

Goal: prove startup-to-observable-output with only explicit low-level facilities.

Required probes:

- UEFI entry or a similarly minimal boot path;
- static data;
- stack use;
- raw-address construction through audited unsafe code;
- volatile serial/MMIO write;
- terminal trap handler;
- source-level and debugger-visible symbol mapping.

Pass condition: output works without importing hosted console/runtime semantics, and volatile operations survive optimization exactly as specified.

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

## Cross-language comparison

For each probe, record at least:

| Dimension | Kero | Rust | Mojo |
|---|---|---|---|
| Safe source annotations | | | |
| Unsafe operations | | | |
| Runtime symbols/dependencies | | | |
| Toolchain patches/workarounds | | | |
| Generated IR/assembly quality | | | |
| Diagnostics | | | |
| Reproducibility | | | |

The purpose is not to win a syntax contest. Prefer the language/toolchain that most cleanly preserves correctness, performance, and maintenance properties for the actual workload.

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

## Exit artifact

When K0-K7 are executable, produce one short decision report containing:

1. pass/fail status per probe and target;
2. remaining compiler/runtime patches;
3. unsoundness or semantic ambiguity found;
4. generated-code regressions relative to Rust/Mojo where material;
5. debugging/tooling gaps;
6. recommendation: Kero kernel, thin substrate + Kero, or Rust bootstrap.

That report, not optimism about eventual language capability, should trigger the kernel-language decision.