# Systems and freestanding validation

Status: research and validation direction. This document does not change the `general-program-v0` source profile.

## Decision

Kero should remain a general-purpose systems language. Kernels, firmware, bootloaders, hypervisors, runtimes, DSP programs, and accelerator-side code should pressure-test the same language rather than create a kernel dialect.

The near-term strategy is therefore:

1. keep `general-program-v0` on its current hosted, single-threaded critical path;
2. add a parallel `systems-freestanding` validation track;
3. express target/runtime differences through build capabilities and provider contracts rather than conditional source semantics;
4. promote only requirements that prove generally useful across low-level workloads;
5. do not call freestanding a stable language profile until the implementation and workload corpus justify that commitment.

The language-level principle is:

> Hosted convenience may be provided by libraries and providers, but core language semantics must not require a hosted OS, libc, global allocator, exception runtime, or a particular implementation backend.

## Capability layers

The standard library should eventually have a capability split equivalent in purpose to:

```text
kero.core
    portable values and compiler/runtime primitives
    no OS requirement
    no allocation requirement

kero.alloc
    owning allocation-backed containers and helpers
    requires an allocator provider

kero.platform
    files, processes, clocks, networking, console, and hosted services
    requires explicit platform providers
```

The names are provisional. The important invariant is that importing or using a core value cannot accidentally introduce a hosted dependency or allocator call.

`@no_alloc` remains a verified source promise rather than a convention. A future allocator-provider abstraction should preserve that property instead of creating ambient allocator behavior.

## Freestanding target contract

A freestanding build must eventually make these inputs explicit and reproducible:

- target triple;
- CPU baseline and target features;
- hosted versus freestanding platform capability;
- code model and relocation model where relevant;
- unwind/trap policy;
- entry symbol;
- linker and linker script;
- output kind: object, static library, executable/image;
- section placement, alignment, and symbol visibility;
- runtime/provider set.

Ambient host facts must never silently change source meaning. The selected target may change layout, available providers, or legal backend operations only through declared target contracts already visible to the compiler and build metadata.

## Runtime independence gate

The validation track should prove that a bounded Kero program can be built with:

- no hosted OS;
- no mandatory libc;
- no mandatory Mojo runtime;
- no mandatory global allocator;
- no exception/unwind dependency;
- no hidden initialization service;
- no unexpected runtime calls in emitted LLVM IR or assembly.

This is an implementation/product gate, not a new syntax feature.

## Allocation

General-program v0 keeps its one runtime-backed allocator. Do not block v0 on custom allocation.

The later systems contract should use an ordinary typed allocator/provider abstraction if that is sufficient. It must support:

- fallible allocation;
- caller-selected allocator when required;
- bump, slab, page, arena, and similar implementations;
- owning objects whose allocator dependency remains explicit enough for correct destruction;
- zero hidden heap use;
- preservation of `@no_alloc` through generic and provider boundaries.

Do not introduce allocator syntax merely to make custom allocation look language-level.

## FFI and ABI

Freestanding and systems work raises stable C interop from ecosystem convenience to a systems priority. The later provider/FFI profile must eventually validate:

- `extern "C"` imports and C exports;
- fixed-width ABI primitives;
- stable C-compatible record layout;
- explicit alignment and a defined packed-layout policy;
- no-unwind boundaries;
- opaque handles;
- function pointers and callbacks;
- foreign ownership, retention, and capture contracts;
- symbols and visibility;
- object/static-library linking.

The ABI must remain narrower than ordinary Kero values. `String`, `List`, dependent views without an explicit foreign contract, captured closures, dynamic protocol values, and implementation-specific runtime values must not become C ABI merely because their current representation happens to fit.

## Failure and critical contexts

The baseline failure rule remains:

```text
typed error -> ordinary control flow and deterministic cleanup
trap/abort  -> terminal failure; cleanup is not guaranteed
```

A freestanding target chooses the terminal trap handler through its runtime/platform contract.

Systems workloads should also research verified negative guarantees beyond `@no_alloc`, especially `no_trap`. The design should not commit spelling yet. The requirement is semantic: code used in interrupt-disabled, allocator, scheduler, real-time, or other critical paths may need the compiler to prove that a callable cannot reach a trapping operation.

Any future `no_trap`, `no_block`, or `no_suspend` promise should follow the same policy as allocation facts:

- infer facts internally whenever possible;
- expose a source-level promise only where callers need a stable contract;
- verify transitively;
- report the shortest violating call path;
- never turn into a general effect-calculus burden for ordinary code.

## Volatile and MMIO

Kero needs explicit unsafe primitives with defined semantics for:

- volatile load/store;
- access width and alignment;
- compiler barriers versus hardware fences;
- raw-address construction;
- address-space distinctions where the target exposes them.

Device registers should remain library types built on those primitives, for example conceptually:

```text
MmioPtr[T]
Register[T, Access]
```

The language should not encode individual devices, register maps, or OS concepts.

Volatile is not synchronization. Atomics/fences retain separate semantics.

## Atomics and memory ordering

The later concurrency/systems profile must validate the conventional memory-order vocabulary:

- relaxed;
- acquire;
- release;
- acquire-release;
- sequentially consistent where provided;
- compare/exchange;
- atomic fetch operations;
- fences.

Kero should not invent a novel memory model without evidence that the established C++/Rust/LLVM terminology is insufficient. The backend must prove architecture-correct lowering on at least x86-64 and AArch64 before this area is considered ready for kernel use.

## Initialization state

Low-level code needs an explicit way to own storage that does not yet contain a valid `T`.

`MaybeUninit[T]` is the current conceptual direction. Its contract should support:

- allocator-returned storage;
- FFI out-pointers;
- DMA buffers;
- packet/page/slab construction;
- placement initialization;
- arrays whose elements become initialized incrementally.

Safe code may write uninitialized storage. Producing or dropping a normal `T` requires compiler-proved initialization or one audited unsafe assertion. `MaybeUninit[T]` itself never drops an uninitialized `T`.

## Assembly and target intrinsics

A narrow unsafe interface is eventually required for:

- inline assembly or compiler intrinsics;
- register constraints;
- clobbers;
- memory side effects;
- `noreturn` operations;
- privileged instructions;
- target-feature-specific operations.

Most systems code should call typed architecture libraries. Assembly is the escape hatch, not the default programming model.

## Interrupt and execution contexts

Do not add kernel-specific control-flow syntax such as `interrupt fn` without evidence.

Prefer ordinary types/capabilities and narrow ABI attributes, for example conceptually:

```text
IrqContext
PreemptDisabled
CpuLocal[T]
```

The compiler may need to know an interrupt ABI or stack convention, but that should remain an ABI property rather than a second function model.

## Address spaces

Kero should eventually distinguish semantic storage classes such as:

- CPU virtual memory;
- physical-address wrappers;
- MMIO;
- device-local memory;
- shared/coherent accelerator memory;
- target-specific GPU/NPU spaces.

Do not expose raw MLIR/LLVM numeric address-space identifiers as portable Kero source meaning. Typed/library concepts should lower into backend-specific address spaces.

Raw pointer provenance is a separate language-design concern and is specified in `raw-pointer-provenance.md`.

## Acceptance conditions

The systems-freestanding track is successful only if emitted artifacts and diagnostics prove the claimed contract. Source that merely looks freestanding is insufficient.

Required evidence includes:

- symbol and relocation inspection;
- LLVM IR and assembly inspection for unexpected runtime calls;
- negative tests for forbidden allocation/provider/runtime dependencies;
- volatile and atomic lowering checks;
- ABI/layout goldens;
- initialization-state pass/fail tests;
- target-specific x86-64 and AArch64 probes;
- debugger/source-map validation;
- raw-pointer/provenance negative tests;
- critical-context tests for allocation and trap guarantees once those contracts exist.

The concrete K0-K7 suite lives in `kernel-readiness.md`.

## What this track must not do

Do not make Kero:

- kernel-specific or Linux-specific;
- capability-OS-specific;
- async by default;
- dependent on MAX or private KGEN dialects;
- dependent on one silicon vendor;
- a Mojo syntax wrapper;
- a language where every pointer carries OS concepts;
- a language where ordinary functions expose IRQ/DMA concerns;
- a language with a broad public effect calculus solely for kernel code.

The systems workload should reveal flaws in Kero's general design. It should not define the language around one OS.