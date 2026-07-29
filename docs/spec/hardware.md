# Hardware and data parallelism

## Boundary

Kero targets high-performance CPUs and accelerators, but hardware is not the
semantic foundation of every program. The language keeps a portable safe core,
then lowers explicit data-layout and execution contracts through MLIR-class
backends. A backend may change; the source-level ownership, error, and
concurrency contracts may not.

## CPU baseline

Ordinary scalar loops are portable. The compiler may vectorize them when the
alias, alignment, and target facts permit it, but vectorization is never a
source-level guarantee.

`Span[T]` plus exclusive `mut Span[T]` gives the compiler a no-alias fact for
safe numeric APIs. Bounds checks remain semantically required and may be
proven away. Build profiles select a portable baseline CPU target; optional
target-specific versions are selected by the build system or runtime dispatch,
not by ambient source configuration.

## Explicit SIMD

When an algorithm requires a vector contract, it will use a small portable
standard-library surface:

```text
Simd[T, N]      # N lanes of T; N is a compile-time value
Mask[N]         # lane mask
```

This is intentionally distinct from `List[T]` and tensors. It exposes lane
wise arithmetic, comparisons, select, reductions, and safe loads/stores. It
does not promise that every `N` maps to one instruction; the backend may split,
widen, or scalarize according to the selected target. Unsafe target intrinsics
remain behind explicit platform modules.

SIMD is deferred until the frontend can preserve these operations to the
backend and report the selected lowering. A surface type without inspectable
lowering would make performance less predictable, not more.

## Data-parallel libraries

The first high-level parallel API should be library-shaped rather than a new
loop syntax: parallel map, chunked iteration, deterministic reductions, and
explicit execution options. A reduction must state its identity and associative
operation; floating-point reproducibility choices must be opt-in and visible.

Ordinary scalar and vector lowering inherits Kero's strict float contract.
Throughput policies that permit reassociation, contraction, reciprocal
approximation, or subnormal flushing name each relaxation and appear in
build metadata or conventional optimization remarks when those interfaces are
supported; “fast math” is not one opaque global switch.

The planned vocabulary is intentionally small:

```text
parallel.map(items, transform)
parallel.reduce(items, identity, combine)
parallel.scan(items, identity, combine)
parallel.for_each_chunk(items, policy, work)
```

These operations describe the dependency structure, not a particular CPU,
thread count, or GPU launch. A policy may request deterministic, reproducible,
or throughput-oriented execution. Any future public optimization remarks must
report the chosen schedule and a fallback to sequential execution.

Bulk closures must be order-independent: no mutable outer capture, no I/O,
no suspension, no unsafe operation, and no dependency on iteration order. The
compiler checks this from the closure's ownership and effect summary. A
reduction additionally declares an identity and associative combine operation;
floating-point reassociation is a separate explicit policy. The implementation
may run sequentially, in chunks on CPUs, or on devices without changing the
program's result under the chosen policy.

Task groups remain for irregular, latency-oriented work. A data-parallel API
can use task groups, a CPU work-stealing runtime, or a GPU backend internally
without changing its semantic contract.

## Device kernels

GPU programming is a future, separate domain. A kernel API must explicitly
name:

- host/device buffer ownership and transfer;
- address space and layout;
- launch geometry and execution granularity;
- synchronization and asynchronous copy;
- allowed allocation and error behavior.

Any unchecked device access must also carry an explicit unsafe marker or a
compiler-checked launch/bounds proof. If the proof cannot be discharged, the
kernel is rejected; a release profile, target feature, or device fault is not
an alternative safety contract. This keeps device memory safety aligned with
the host rule that optimization may remove a check only after proving the
access safe.

The kernel domain will distinguish a global logical tensor from its physical
placement. Shape, layout, address space, and device partitioning are explicit
kernel facts, never inferred from a host `TaskGroup`. A future spelling may use
types in the family `Tensor[T, Shape, Layout, Space]` and a device mesh/shard
descriptor, but no syntax is committed until real CPU/GPU examples validate
it.

Kernel asynchronous copies are not host `async`. They have a device-local
transfer lifecycle: initiate copy, perform independent work, then explicitly
wait before reading the destination. The type/lowering model must preserve that
ordering, alignment, and address-space requirements.

### Algorithm, placement, and schedule

Kero will separate three decisions in the data-parallel/kernel layer:

1. **algorithm:** the mathematical operation and data dependencies;
2. **placement:** device mesh, sharding, and address space;
3. **schedule:** tiling, vector width, fusion, launch shape, and copy overlap.

The compiler owns a portable default schedule. Expert tuning is an explicit,
versioned schedule/profile artifact or call-site policy—not hidden global
compiler state and not an alternative meaning for ordinary Kero code. This
allows autotuning without making tuned code unreadable or unreviewable.

Host `async`, regions, and task groups do not implicitly exist inside a device
kernel. Device code will have a restricted kernel subset with no hidden heap
allocation, no dynamic dispatch, and an explicit buffer lifetime boundary.

Typed thread or collective granularity is promising for a later kernel layer,
not for general Kero. It should be introduced only with enough real kernels to
show that it prevents errors without making scalar code carry GPU concepts.

## Backend contract

The frontend preserves source locations, ownership facts, no-alias facts,
allocation summaries, and explicit SIMD/data-layout operations into its
intermediate representation. Lowering then uses target-independent vector and
GPU layers before target-specific code generation. Conventional emitted IR and
opt-in optimization remarks, when supported, must distinguish scalarized,
vectorized, parallelized, and offloaded paths and give missed-optimization
reasons when the backend can do so reliably.
