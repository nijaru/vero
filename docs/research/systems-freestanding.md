# Freestanding and low-level systems semantics

Status: **active vNext design direction**.

Kero should be usable for kernels, boot/runtime code, firmware, embedded systems, allocators, device drivers, real-time software, and low-level FFI without becoming a kernel-specific language or forcing application code to carry low-level ceremony.

## Decision summary

1. **Freestanding is a target/runtime capability profile, not a second source language.** The same Kero ownership, types, errors, generics, modules, and KIR rules apply.
2. The standard ecosystem is layered conceptually into `core` (no allocator/OS), `alloc` (allocator-backed ownership/collections), and `platform` (filesystem/network/process/runtime services). Exact package paths remain tooling design.
3. `core` must compile without heap allocation, libc, threads, filesystem, process runtime, or language-owned startup/shutdown machinery.
4. Hosted Kero may provide a default runtime allocator for ergonomic `Box`/`List`/`String` construction; freestanding code has no ambient allocator unless the target/runtime explicitly installs/provides one.
5. Allocation is always semantically visible through allocating APIs and effect metadata. `@no_alloc` remains transitive regardless of whether an allocator is available.
6. Custom allocator support is foundational but primarily a library/provider contract, not a second ownership system. Owning containers can be constructed against explicit allocator/domain providers when required.
7. In-place/result-place construction is the universal initialization mechanism; low-level uninitialized storage uses an explicit `Uninit[T]`/storage primitive and never masquerades as a valid `T`.
8. Volatile access is an explicit unsafe memory operation/typed MMIO wrapper, **not** a general `volatile T` qualifier and not a concurrency primitive.
9. MMIO/physical/device memory authority is established through typed platform capabilities/providers, carrying address-space/range/access permissions when the platform can express them.
10. Pointer address space is part of pointer/KIR semantics. Host/device/physical/accelerator pointers are not implicitly interchangeable even if their machine representation matches.
11. Inline assembly is unsafe, target-specific, operand/clobber constrained, and explicit about memory/control-flow effects.
12. Naked functions contain only assembly (plus compile-time constants/symbol references) under an explicit ABI; ordinary Kero statements are not allowed in a naked body.
13. Link-section, fixed-symbol, raw linkage, and similar placement attributes that can violate runtime/ABI invariants are explicit unsafe contracts.
14. Interrupt/trap handlers use target-defined ABI/profile contracts and can call ordinary safe Kero only when those callees satisfy the handler's effect/target restrictions.
15. Traps never unwind. A freestanding target supplies a terminal trap handler/policy; `@no_trap` can verify code that cannot rely on one.
16. Linker scripts, memory maps, startup objects, architecture feature sets, sanitizer/mitigation flags, and external object files are declared hermetic build inputs—not source-global magical state.
17. Architecture intrinsics live in explicit target modules with compile-time target-feature checking; unsupported use is a compile error.
18. KIR preserves address spaces, alignment, volatile/atomic distinction, sections/linkage, ABI, target-feature requirements, and unsafe obligations through lowering.
19. The kernel remains a K0–K7 validation workload alongside embedded, allocator, driver, runtime, networking, database, and DSP tests; it does not define general-language syntax.

## 1. One language, multiple capability profiles

A freestanding build should not change what an expression means.

The following semantics remain identical:

- integer overflow/traps;
- ownership and destruction;
- `Result`/`?`;
- `Ref`/projections;
- raw pointer provenance;
- generic/protocol behavior;
- pattern matching;
- evaluation order.

What changes is which runtime/library capabilities the selected target supplies.

For example, a target may lack:

- process startup supplied by an OS;
- heap allocator;
- TLS;
- threads;
- filesystem/networking;
- floating-point register use in interrupt context;
- dynamic linking;
- unwinding (Kero does not depend on it anyway).

The compiler diagnoses attempts to use unavailable platform capabilities.

Do not fork syntax/semantics into “normal Kero” and “kernel Kero.”

## 2. Conceptual library layers

### Core

Available everywhere the target can execute Kero:

- fixed-width numerics;
- tuples/structs/enums;
- `Result`/optional;
- ownership/destruction;
- fixed arrays/spans/references;
- raw pointers/provenance primitives;
- atomics supported by target;
- `Uninit`/layout operations;
- formatting pieces that do not allocate only when explicitly provided output sinks/storage;
- target intrinsics/modules.

No allocator or OS dependency.

### Alloc

Requires an allocation provider/runtime contract:

- `Box`;
- growable `List`;
- owning growable `String`;
- maps/sets needing dynamic storage;
- explicit `Shared`/`Weak`;
- allocator/arena/domain abstractions.

### Platform

Hosted/runtime capabilities:

- files/paths;
- console;
- sockets;
- clocks/timers;
- processes;
- thread/executor runtime;
- entropy;
- dynamic loading;
- platform devices/services.

Exact module organization should follow actual stdlib design; this is a semantic dependency layering rule.

## 3. Hosted default allocator without hidden allocation

Application ergonomics justify a default process/runtime allocator when the target supplies one.

Thus hosted code may write conceptually:

```text
let items = List[T].new()
let value = Box.new(...)
```

without passing an allocator through every function.

This does **not** make allocation implicit:

- the constructor/type operation is known to allocate;
- effect metadata reports allocation;
- `@no_alloc` rejects it;
- allocation failure semantics are explicit (`try_new`/fallible variant where the runtime profile permits recoverable OOM, or target-defined abort policy for infallible convenience forms);
- diagnostics/tooling show the allocation site/provider.

Kero should not copy Zig's universal allocator-parameter convention into every application API merely to support kernels.

## 4. Freestanding allocator availability

A freestanding target starts with **no allocator authority**.

Options are explicit:

1. code uses only `core` and caller-provided storage;
2. the program supplies/installs a target-wide allocator provider at startup;
3. an API/container is constructed with an explicit allocator/arena/domain;
4. fixed-capacity/storage-backed variants avoid dynamic allocation.

Once a runtime installs a default allocator, ordinary allocating constructors may become available in that target profile, but their allocation effect remains unchanged.

The build/interface metadata records which allocator contract backs the default.

## 5. Custom allocator abstraction

Rust's allocator API has spent more than a decade evolving because allocator choice interacts with container types, global defaults, and API compatibility. Kero should establish the semantic boundary early but avoid overparameterizing every collection type prematurely.

Required semantics:

- allocator is an ordinary typed capability/provider with allocate/deallocate/reallocate/layout operations;
- allocation returns storage/provenance appropriate to the allocator's domain;
- deallocation must return storage to the same compatible allocator/domain;
- allocator lifetime must outlive owned allocations that depend on it;
- allocator thread-safety is represented through ordinary `Send`/`Sync`/provider contracts;
- failure is typed when the API promises recoverable allocation;
- no allocator callback can secretly move/rewrite a non-relocatable live object.

Possible surface strategies to prototype:

- owning collection stores an allocator handle/provider reference;
- generic allocator-specialized container where zero dynamic dispatch is required;
- process-global/default allocator for ordinary hosted construction;
- arena/domain owner amortizing allocator identity.

Do not freeze one universal allocator type parameter in every `List[T]` until workload/code-size evidence supports it.

## 6. Allocation failure

Two useful API layers can coexist:

```text
Box.new(value)          # convenience; target/runtime documented terminal OOM policy
Box.try_new(value)      # Result[..., AllocError]
```

Exact naming open.

Freestanding/reliability-sensitive code can use fallible forms exclusively or `@no_alloc`.

An infallible allocator operation that cannot satisfy a request follows the target's terminal trap/abort/OOM handler. It does not unwind and does not fabricate a null valid owner.

The language itself does not assume operating-system overcommit semantics.

## 7. Uninitialized storage

Low-level code needs storage before a valid `T` exists.

Conceptual primitive:

```text
Uninit[T]
```

or an untyped storage/place form.

Rules:

- constructing `Uninit[T]` does not construct `T`;
- no `Drop[T]` runs while the place remains uninitialized;
- initialization is tracked per sub-place where partial construction is supported;
- converting to initialized `T` requires proof every required field/byte invariant is satisfied;
- reading before initialization is invalid/unsafe and never a safe zero/default value;
- FFI out parameters reuse the same state model.

Ordinary constructors use result-place initialization and should not expose `Uninit` to callers unnecessarily.

## 8. Placement initialization

Containers, slabs, DMA buffers, static slots, and foreign caller-owned storage need construction directly into supplied storage.

The semantic operation is “initialize this destination place as `T`,” not “construct temporary `T`, memcpy it here.”

The API may expose an initialization target/placement capability, but exact `emplace`/`out`/`init_in` syntax remains open.

Requirements:

- alignment/size/provenance validated;
- destination known uninitialized or old value explicitly destroyed/replaced;
- failure leaves a statically defined initialized-state result/guard;
- non-relocatable values can be constructed directly in final position;
- KIR contains explicit init transitions.

## 9. Address spaces

Pointer semantics should include an address-space identity/capability.

Conceptually:

```text
RawPtr[T, Space]
```

though exact type parameter/source exposure can be reduced for ordinary host pointers.

Potential spaces:

- normal host virtual memory;
- kernel physical/direct-map capabilities;
- MMIO/device regions;
- GPU global/shared/local memory;
- accelerator-specific spaces.

A pointer conversion between spaces requires an explicit target/provider operation; identical bit width does not prove equivalent dereference semantics.

`Ref[T]`/`Span[T]` can only form when the selected execution domain can safely access the underlying space under the reference contract.

KIR/MLIR preserve address-space information for optimization/lowering.

## 10. MMIO authority

A numeric address alone is not safe MMIO authority.

Platform/bootstrap unsafe code establishes a typed region capability from firmware/device-tree/ACPI/static platform knowledge:

```text
MmioRegion
```

working concept.

The region knows/proves:

- address range;
- access permissions;
- address space;
- device/register access constraints known to the provider;
- lifetime/ownership of the mapping.

Safe driver wrappers can then expose typed register operations over the region.

This aligns well with CHERI-style hardware, where capabilities can bound MMIO ranges, while still lowering to ordinary addresses on conventional systems.

## 11. Volatile access

Volatile is an **operation property**, not a general ownership/type qualifier.

Conceptual primitives/wrappers perform:

```text
volatile_load(ptr)
volatile_store(ptr, value)
```

or typed `Mmio` register methods.

A volatile access guarantees that the specified memory transaction is emitted/observable according to the target volatile contract and cannot be removed as an ordinary redundant memory operation.

It does **not**:

- make the access atomic;
- create inter-thread happens-before;
- solve device ordering/barriers;
- validate the pointer/address;
- make ordinary shared mutation safe.

Zig's documentation explicitly separates volatile/MMIO from atomics; Kero should make that separation structural in KIR.

## 12. Device barriers

CPU thread fences and device/MMIO barriers can differ materially by architecture.

Platform/arch modules provide appropriate operations such as:

- compiler barrier;
- CPU memory fence;
- device I/O fence/barrier;
- cache maintenance;
- instruction synchronization.

Do not map all of them onto `MemoryOrder.SeqCst` atomics.

A safe device abstraction can hide the exact architecture barrier sequence behind a typed register/queue API after unsafe validation.

## 13. Inline assembly

Inline assembly is unsafe because the compiler cannot prove the instructions preserve Kero invariants.

The interface should be structured rather than raw string substitution:

- target-specific assembly template/string;
- typed input/output/inout operands;
- explicit register classes/constraints;
- explicit clobbers;
- options such as no-memory/read-only/preserves-flags/no-return where supported;
- explicit labels/control-flow form if admitted;
- const and symbol operands distinct from runtime values.

Unsafe obligations include:

- ABI preservation;
- register validity;
- stack pointer/alignment;
- initialized output values;
- memory/provenance assumptions;
- control flow returning exactly as declared;
- no hidden unwind.

False `nomem`/purity/clobber claims are unsafe-contract violations and may cause undefined behavior.

## 14. Assembly and KIR optimization

KIR represents assembly as a barrier/node with declared operands/effects rather than opaque source text lost before optimization.

The compiler may reorder around an asm block only according to the declared clobber/memory/effect contract.

Source maps retain the assembly location.

Backends reject unsupported architecture syntax/register classes at compile time.

## 15. Naked functions

Use a constrained design similar to Rust's eventual constrained naked-function direction:

- explicit non-Kero ABI/calling convention;
- body consists solely of one assembly/naked-assembly form plus compile-time constants/symbol references;
- no ordinary local variables, calls, destructors, defer, stack allocations, or Kero statements;
- compiler emits no prologue/epilogue/instrumentation that violates the naked contract;
- assembly must preserve/implement the declared calling convention or the whole declaration is unsafe.

This is safer than allowing arbitrary Kero statements in a function after disabling the compiler's normal stack-frame assumptions.

## 16. Global assembly

Some boot/runtime/architecture work requires assembler directives, vector tables, handcrafted entry stubs, or objects outside ordinary functions.

Support can be provided as a declared assembly source/build artifact or a constrained global-assembly facility.

Prefer build-graph source artifacts for large assembly modules and a small source facility for nearby symbols/constants.

Global assembly is target-specific and unsafe when it defines symbols/memory contracts consumed by Kero.

Exact syntax can remain open.

## 17. Link sections and placement

Placing a function/static into a linker section can violate executable/read-only/TLS/startup assumptions. Rust now treats `link_section` as an unsafe attribute; Kero should establish the obligation directly.

Conceptually:

```text
unsafe @section(".vectors")
static TABLE = ...
```

Exact syntax open.

The build target/linker contract validates section availability/alignment where possible.

For higher-level common uses, prefer semantic attributes such as “interrupt vector entry” or “retain this static” when the compiler/linker can generate the correct target section itself rather than making users spell section names.

## 18. Alignment and layout attributes

Requesting increased alignment can be a safe representation request when the compiler can satisfy it.

Reducing alignment/packing requires the unaligned-access rules from FFI/layout semantics and may make reference formation unavailable.

Fixed physical addresses are not ordinary static-variable attributes; they require linker/memory-map/platform contracts or unsafe address-space region construction.

Do not conflate alignment, packing, section placement, and address assignment under one generic `repr` bag.

## 19. Symbol/export/linkage controls

Stable external symbol naming uses the explicit FFI/export model.

Low-level weak/linkonce/comdat/alias controls should be exposed only when concrete linker/runtime workloads require them and with clearly documented object-format semantics.

Prefer manifest/build-link graph controls over general language syntax for linker implementation details.

No implicit name-mangling promise becomes stable ABI for ordinary Kero functions.

## 20. Entry points

Hosted programs use the normal Kero runtime `main` contract.

Freestanding targets declare entry symbols explicitly through target manifest/ABI/export metadata, e.g. reset vector/boot entry/kernel entry.

The entry function:

- has an explicit ABI/signature;
- receives only platform-defined initialized state;
- does not assume allocator/platform services until initialized;
- can construct explicit runtime/context owners;
- has target-defined return/no-return behavior.

There is no hidden module initialization before entry.

## 21. Interrupt and trap handlers

A target profile can define recognized handler ABIs.

A compiler-generated handler prologue/epilogue is preferable when the architecture ABI is known, because the compiler can preserve registers/stack/unwind metadata correctly.

Handler body is ordinary Kero **subject to a stricter effect capability** such as:

- no suspension;
- no blocking locks;
- no dynamic allocation unless the platform explicitly provides an interrupt-safe allocator and API (default: reject);
- only guaranteed lock-free atomics where required;
- restricted FFI;
- restricted floating/vector register usage depending on save/restore policy;
- no operations whose destructors violate handler constraints.

The exact surface can be a target ABI + compiler inferred/required effect set; avoid a separate handler language.

For unusual entry semantics, use a naked assembly stub that establishes a normal Kero-compatible frame before calling a safe/internal handler.

## 22. Signal handlers

Hosted POSIX-style signal handlers are related but not identical to hardware interrupts.

They have platform-defined async-signal-safe constraints and can interrupt code on the same thread.

Treat them as explicit platform FFI/profile APIs with compiler/tooling restrictions where known; do not claim the general interrupt profile automatically matches every OS signal contract.

## 23. Trap/abort handler

Kero traps do not unwind.

A target supplies a terminal trap implementation/policy:

- hosted process abort/report;
- kernel panic/bug handler;
- firmware reset/halt;
- debugger breakpoint then halt.

The handler cannot resume the trapped Kero operation as if the violated safety precondition had not happened.

`@no_trap` code proves it cannot reach this path under its declared preconditions.

Trap reporting may be minimal in freestanding builds and rich in hosted builds without changing source semantics.

## 24. Target features and intrinsics

Architecture-specific operations are namespaced:

```text
std.arch.x86_64...
std.arch.aarch64...
std.arch.riscv...
```

working organization.

An intrinsic declaration records required ISA feature(s). Calling it requires:

- build target guarantees the feature; or
- explicit runtime feature dispatch branch proven before call; or
- a function specialized/annotated for that feature and only invoked through a valid dispatch boundary.

Do not generate instructions based on the build host's CPU implicitly.

Compiler diagnostics identify the missing target feature.

## 25. Function target specialization

Libraries may need baseline + optimized implementations.

Support should eventually allow explicit per-function target feature contracts and safe runtime dispatch helpers.

Do not let target-feature annotations weaken memory/ownership/numeric safety.

A target feature can change available instructions/vector widths, not source overflow/alias semantics.

## 26. Floating-point/vector use in low-level profiles

Kero core numeric types remain language types, but a particular interrupt/kernel/runtime profile may prohibit or constrain floating/SIMD use where saving those registers is unavailable/too costly.

This should be expressed as target/effect/profile restrictions rather than removing `F32` from the language in freestanding mode.

DSP/embedded targets that provide FP/SIMD can use them normally.

## 27. TLS

Thread-local storage is a platform/runtime capability, not part of freestanding core.

Targets with TLS can expose explicit `thread_local` storage APIs/declarations once initialization/destruction/reentrancy are specified.

Kernel per-CPU storage is a separate platform abstraction and should not be disguised as hosted TLS if its access/preemption semantics differ.

Exact source surface is deferred.

## 28. Static/global storage

Keep static initialization simple:

- compile-time initialized immutable data;
- explicitly mutable static storage only behind unsafe/interior-mutability/synchronization contracts;
- no hidden runtime constructors/destructors;
- explicit startup-owned global runtime state when necessary.

A `static` requiring runtime resource initialization uses an explicit once/lazy/runtime context rather than a compiler-generated init function.

This composes with the module no-init rule.

## 29. Link/build inputs

The hermetic target/build specification can declare:

- target triple/profile;
- CPU/features;
- linker + linker script;
- memory map;
- startup/runtime objects;
- libraries/object archives;
- section retention/GC policy;
- branch/control-flow protections;
- sanitizers/mitigations;
- relocation/code model;
- panic/trap handler;
- default allocator provider;
- platform capability modules.

Rust for Linux's continuing dependency on many compiler `-Z` flags demonstrates why these settings must become a stable **toolchain target contract**, not undocumented backend command-line escape hatches.

Not every compiler optimization flag belongs in source syntax.

## 30. Sanitizers and low-level validation

Freestanding profiles should support sanitizer instrumentation where runtime/platform support exists:

- address/kernel-address sanitizer;
- memory/init sanitizer;
- thread/data-race sanitizer where threading model fits;
- Kero borrow/provenance sanitizer;
- control-flow integrity;
- stack/return protections.

Instrumentation must preserve defined safe semantics and target ABI contracts.

A kernel/firmware target can select platform-specific sanitizer runtime adapters through the build graph.

## 31. Debug information and observability

Low-level usability requires:

- DWARF/codeview/source mappings;
- stable symbol/source association;
- pretty-printer/type metadata where feasible;
- KIR-to-machine origin chains;
- generated asm/IR inspection commands;
- deterministic object/disassembly output for conformance.

Do not make debugging a post-v1 ecosystem concern; the systems validation gate includes it.

## 32. K0–K7 systems readiness suite

Retain a staged systems corpus:

### K0 — freestanding object

Compile/link a function/object with no hosted runtime dependency; inspect symbols/relocations/sections.

### K1 — entry + serial/MMIO

Boot/minimal target entry and emit output through a typed MMIO/serial wrapper.

### K2 — memory

Static pages, physical/virtual mappings, allocator/slab, `Uninit`, placement initialization, provenance checks.

### K3 — CPU control

Interrupt masking, architecture registers, barriers, trap/interrupt entry.

### K4 — FFI

C ABI imports/exports, callbacks, packed/opaque structs, no-unwind boundary.

### K5 — architecture parity

At least x86-64 and AArch64 equivalents, with RISC-V as a useful next validation target.

### K6 — codegen inspection

KIR/MLIR/LLVM/assembly evidence for no hidden allocation, correct volatile/atomic/barrier/address-space lowering.

### K7 — debugging/hardening

Source-level debugging, sanitizer/CFI/stack protection, diagnostic quality, crash/trap reporting.

Passing these makes Kero systems-ready; it does not mean kernel-specific syntax enters the general language.

## Open items

Leave these surface/runtime choices open until implementation evidence:

1. exact core/alloc/platform package/module names;
2. allocator trait/provider API and whether containers store erased vs generic allocator identity;
3. OOM convenience-policy defaults by hosted profile;
4. `Uninit`/placement API spelling;
5. source exposure of pointer address-space parameter versus inferred/compiler-known spaces;
6. volatile intrinsic vs `VolatileRef`/MMIO wrapper library surface;
7. inline/global assembly syntax;
8. interrupt handler attribute/ABI spelling;
9. low-level linkage/section attribute spelling;
10. TLS/per-CPU APIs;
11. exact target-manifest schema.

The semantic capability boundaries can be implemented without freezing these forms.

## Acceptance workloads beyond the kernel

Also require:

- microcontroller firmware with no allocator;
- firmware with a fixed arena allocator;
- real-time audio/DSP callback under `@no_alloc`/no-block policy;
- userspace custom allocator benchmark;
- database page/slab allocator;
- NIC/device DMA ring with stable/non-relocatable buffers;
- embedded interrupt handler + lock-free queue;
- accelerator buffer/address-space adapter;
- C library integration with caller-supplied allocator;
- bootloader/runtime entry code.

This prevents kernel requirements from overfitting the general systems model.
