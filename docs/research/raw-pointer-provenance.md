# Raw pointer provenance

Status: research direction. This document does not change `general-program-v0` syntax or commit final raw-pointer APIs.

## Decision

Kero's raw-pointer model must treat a pointer as more than an integer address.

A mature systems language needs a precise abstract-machine rule for where a pointer came from, which allocation or external object it may access, what bounds/permissions remain, and when integer-address conversion loses information.

The language should be compatible with modern optimizer provenance models and capability-pointer hardware without imposing runtime metadata on ordinary pointers.

The core rule is:

> An address identifies where bytes are located. Provenance establishes why a pointer is permitted to access them. Safe code must never recover access authority from an arbitrary integer alone.

## Why this matters

A simplistic `pointer == integer address` model causes problems in exactly the workloads Kero wants to support:

- allocator implementations;
- FFI and foreign-owned storage;
- memory-mapped files;
- kernels and page tables;
- MMIO;
- DMA;
- lock-free data structures;
- tagged pointers;
- JIT/runtime memory;
- capability architectures such as CHERI;
- LLVM optimizations that rely on alias/provenance facts.

The language must define enough semantics that optimizers, unsafe-library authors, and future hardware backends agree on which transformations are legal.

## Prior-art conclusions

### Rust strict/exposed provenance

Rust's current direction separates strict provenance-preserving operations from operations that expose an address and later attempt to reconstruct a pointer from that exposed address.

Useful lesson for Kero:

- ordinary pointer arithmetic should preserve provenance;
- obtaining a numeric address should not imply that converting the number back recreates the original access authority;
- unavoidable address-roundtrip use cases need one explicit unsafe/exposed path rather than silently weakening all pointers.

References:

- <https://doc.rust-lang.org/std/ptr/index.html#provenance>
- <https://doc.rust-lang.org/std/ptr/index.html#strict-provenance>

### CHERI

CHERI-family pointers/capabilities contain bounds, permissions, validity, and provenance information that cannot in general be reconstructed from a plain integer address.

Useful lesson for Kero:

- source semantics must not require every pointer to round-trip through `UInt` losslessly;
- pointer offset/address operations should preserve an existing capability when possible;
- integer-address APIs must remain explicitly lower-level than ordinary pointer manipulation.

References:

- <https://www.cl.cam.ac.uk/research/security/ctsrd/cheri/>
- <https://cheriot.org/>

## Conceptual pointer model

A checked raw pointer can be modeled abstractly as:

```text
Pointer = {
    address,
    provenance,
    permissions,
    address_space,
    type/alignment expectations,
}
```

This is a semantic model, not a required runtime representation. On conventional CPUs the backend may represent most `RawPtr[T]` values as one machine word. On capability hardware, the native representation may carry additional bounds/permission state.

Kero must not define semantics that force the conventional representation onto every target.

## Pointer creation domains

A raw pointer may originate from a finite set of semantic sources:

1. an existing owned or borrowed Kero object;
2. an allocator result;
3. static storage;
4. a foreign function whose contract returns access to foreign storage;
5. a memory-mapping/device/platform provider;
6. an explicit exposed-address reconstruction inside `unsafe`;
7. a target/architecture primitive for physical/MMIO memory.

The compiler and unsafe API contract should preserve which category established the pointer where that distinction affects validity or optimization.

## Strict provenance-preserving operations

Ordinary raw-pointer operations should preserve the source pointer's provenance.

Conceptually useful operations include:

```text
ptr.addr()                 # obtain numeric address only
ptr.with_addr(addr)        # change address while retaining ptr provenance
ptr.offset(elements)       # typed offset under pointer arithmetic rules
ptr.byte_offset(bytes)     # byte offset under pointer arithmetic rules
ptr.cast[U]()              # representation/type reinterpretation, preserving provenance
```

The exact names are open.

The important distinction is that `with_addr`-style operations derive a new pointer from an existing pointer. They do not create authority from the numeric address.

## Address exposure and reconstruction

Some real systems interfaces require pointer bits to cross an integer boundary:

- tagged-pointer layouts;
- kernel page-table encodings;
- hardware descriptor rings;
- foreign ABIs;
- serialization of process-local addresses for debugging/runtime metadata;
- operating-system or firmware APIs that traffic in integer addresses.

Kero should support this, but make the semantic weakening explicit.

A conceptual model is:

```text
let a = unsafe expose_address(ptr)
let p = unsafe pointer_from_exposed_address[T](a)
```

Exact spelling remains open.

The contract should state that:

- exposure records or semantically permits a later reconstruction according to the target model;
- reconstruction is unsafe because validity, alignment, initialization, liveness, bounds, and permissions are not proven merely by the integer;
- optimizers may not infer that any arbitrary integer conversion creates access to an unrelated live allocation;
- capability targets may require runtime/platform assistance or reject unsupported reconstruction patterns.

Do not make every `.addr()` call an implicit global provenance exposure if a stricter distinction can be maintained.

## Pointer and allocation bounds

Provenance should identify at least the storage object or external access domain from which a pointer derives.

Pointer arithmetic may form addresses used for comparison or one-past-end reasoning according to the eventual rules, but dereference requires that the access be within the live storage permitted by the pointer's provenance and satisfy alignment/initialization requirements.

Kero should avoid specifying undefined behavior merely to copy C. However, impossible or invalid unsafe accesses may still have undefined/poison-like consequences at the compiler contract boundary if no practical checked semantics can preserve zero-overhead systems programming. Those cases must be narrowly documented rather than implied by “unsafe means anything.”

## Unsafe does not erase ordinary checks

Entering `unsafe` permits specifically unsafe operations. It does not disable:

- type checking;
- affine move checking;
- ordinary initialization tracking;
- drop-state tracking;
- control-flow validity;
- dependency-set checking for safe values already constructed.

A raw-pointer dereference may be unsafe, but moving the same affine owner twice remains invalid source.

## Re-establishing safe views

Low-level libraries need an audited way to turn raw/external storage into safe Kero views.

Such a constructor must establish, explicitly or through compiler-known primitives:

- valid address and extent;
- required alignment;
- initialization state;
- element representation validity;
- shared versus exclusive access;
- provenance/dependency anchor;
- lifetime/retention obligation;
- address-space compatibility.

Conceptually:

```text
unsafe fn Span.from_raw_parts(...)
unsafe fn MutSpan.from_raw_parts(...)
```

The exact APIs should be co-designed with `dependent-values.md` and public FFI.

Once a safe `Span`, `Ref`, or other dependent view is created, ordinary dependency and borrow rules apply again. Unsafe code should be concentrated at the reconstruction boundary rather than leaking raw pointers throughout callers.

## Physical addresses and MMIO

A physical address is not an ordinary `RawPtr[T]`.

Kernels and firmware should use distinct library types such as conceptually:

```text
PhysicalAddress
VirtualAddress
MmioAddress
MmioPtr[T]
```

A platform mapping operation may transform a physical/MMIO address into a dereferenceable pointer or view under an explicit unsafe/provider contract.

This distinction prevents code from accidentally treating an address value from a page table or device register as directly dereferenceable process memory.

## Address spaces

`RawPtr[T]` should not expose backend numeric address-space identifiers in portable source.

A future address-space-aware pointer/view abstraction may carry semantic categories that lower to target-specific LLVM/MLIR address spaces. The compiler must reject invalid cross-space casts unless an explicit platform primitive establishes the mapping.

## FFI

Foreign pointers require a contract covering:

- nullability;
- ownership/retention;
- mutability/exclusivity;
- valid length when constructing spans;
- initialization;
- lifetime relative to the foreign owner;
- thread/task transfer where relevant;
- callback capture/retention.

C pointer representation compatibility must not imply safe Kero provenance.

A safe wrapper is responsible for turning the foreign contract into a normal Kero owner or dependent view.

## KIR requirements

KIR should preserve enough pointer facts for validation and optimization without making abstract provenance a runtime ABI.

Potential facts include:

- pointer-producing operation/source;
- address space;
- raw versus safe-view boundary;
- shared/exclusive access conclusion;
- noalias facts proven by ownership/borrowing;
- explicit exposed-address operations;
- unsafe assumptions used to reconstruct a safe view.

Backend lowering may erase compile-time provenance identities when the target IR has captured all required alias/access constraints.

Do not attach stronger LLVM alias metadata than Kero has actually proved.

## Diagnostics

Unsafe/provenance diagnostics should name the failed obligation rather than emit generic pointer errors.

Examples:

- “pointer address is known, but no live provenance permits dereference”;
- “safe view outlives the foreign owner declared by this wrapper”;
- “exclusive view overlaps an existing shared dependency”;
- “pointer reconstructed from exposed address requires `unsafe`”;
- “physical address must be mapped before dereference”;
- “target cannot represent this integer-to-capability reconstruction.”

Machine-readable diagnostics should expose the same obligation category for tooling/agents.

## Acceptance corpus

Do not stabilize raw-pointer semantics until the following have explicit compile/pass/fail and emitted-code tests:

1. pointer arithmetic within one allocation;
2. address extraction followed by provenance-preserving `with_addr` reconstruction;
3. explicit exposed-address round trip;
4. rejection/unsafe requirement for arbitrary integer-to-pointer reconstruction;
5. safe span rebuilt from an allocator/raw pointer with a live owner;
6. rejection of a safe view after its external owner is invalidated;
7. tagged pointer that preserves or explicitly exposes provenance;
8. C allocation returned through FFI and safely wrapped;
9. MMIO access that uses volatile semantics without pretending to be ordinary memory;
10. physical-address mapping into virtual storage;
11. noalias optimization from two proven-disjoint mutable views;
12. CHERI-oriented compile/design audit proving the source model does not require lossy capability-to-integer round trips.

The K2/K6 systems probes in `kernel-readiness.md` should exercise these cases against real optimizer output.

## Decisions intentionally open

- final source API names;
- whether exposed addresses use a distinct nominal value type or ordinary integers plus audited operations;
- exact one-past-end/address-comparison rules;
- how much provenance identity remains explicit in KIR after borrow checking;
- whether capability targets require additional pointer capability/permission APIs;
- final MMIO/physical-address library types;
- exact undefined/trapping behavior of invalid unsafe dereference operations.

These should be settled from implementation experiments and systems workloads, not by copying one language's surface API verbatim.