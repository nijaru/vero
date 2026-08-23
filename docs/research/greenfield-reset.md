# Kero greenfield design reset — 2026-08

Status: active design proposal on an unstable language. Compatibility with the current preview is explicitly **not** a goal where compatibility would preserve a weaker design.

## Purpose

Kero should be designed from the target properties backward rather than treating the current grammar or v0 restrictions as sunk cost.

Target properties:

- Rust-class static memory safety for safe code;
- deterministic destruction and no mandatory GC/implicit RC;
- predictable allocation, control-flow, and synchronization cost;
- substantially less lifetime/borrow surface complexity than Rust;
- usable from freestanding/kernel/firmware code through normal applications;
- strong zero-copy and data-oriented abstractions;
- excellent optimization without requiring programmers to write optimizer-shaped code;
- one readable, canonical language for humans and coding agents;
- machine-readable compiler facts and diagnostics;
- no dependence on Mojo/MAX/private backend internals, while retaining strong interop and MLIR lowering opportunities.

The goal is not “Rust with prettier syntax” or “Mojo without MAX.” Kero should take the best current ideas and choose a smaller semantic nucleus.

## Executive decisions

### Keep

The following current directions remain strong even under a greenfield reset:

1. affine ownership for non-`Copy` values;
2. immutable `let` / mutable `var` bindings;
3. read-only function parameters by default;
4. explicit `mut` exclusive access and `owned` ownership transfer;
5. explicit `consume(...)` at destructive call boundaries for named affine values;
6. deterministic `Drop` and unconditional `defer`;
7. no exceptions in portable Kero — typed `Result`/`Optional` instead;
8. safe bounds checks that cannot disappear merely because optimization is enabled;
9. explicit allocation and verified `@no_alloc`;
10. no hidden GC, RC, boxing, dynamic dispatch, or allocator selection;
11. expression-oriented control flow;
12. indentation + colon blocks and braces reserved for data assembly;
13. monomorphized static protocols/generics by default;
14. one Kero-owned semantic IR/KIR contract;
15. explicit provider/platform boundaries;
16. structured concurrency rather than detached-task-by-default semantics;
17. algorithm / placement / schedule separation for heterogeneous compute.

### Change

The current design should change materially in these areas:

1. replace `borrow T` return/type syntax and compiler-special stored-view exceptions with a general dependent-value model;
2. introduce first-class `Ref[T]`, `MutRef[T]`, `Span[T]`, and `MutSpan[T]`;
3. make dependency/provenance a structural compiler fact that flows through arbitrary user-defined values;
4. support multi-source dependent results by inference and API metadata rather than rejecting them;
5. define places/projections/reborrowing as part of the semantic nucleus;
6. design a path for user-defined reference/projection abstractions before built-in references become permanently privileged;
7. define strict raw-pointer provenance and address semantics before FFI/kernel stabilization;
8. add a verified `@no_trap` contract alongside `@no_alloc`;
9. promote associated types and borrowing iteration earlier than the current roadmap suggests;
10. simplify canonical surface syntax by removing redundant aliases and overloaded punctuation where it provides little value;
11. specify a language-level abstract machine earlier, rather than allowing backend behavior to define pointer/access semantics implicitly;
12. make compiler semantic APIs/diagnostics a first-class language product for agent-led development.

## 1. Ownership: retain the three-mode call model

Kero's current call ownership model is unusually good and should not be changed merely because the rest of the language is unstable.

```text
fn inspect(data: Buffer):          # shared read access
    ...

fn clear(mut data: Buffer):        # exclusive mutable access
    ...

fn store(owned data: Buffer):      # callee takes ownership
    ...
```

Why keep this:

- the common read path is annotation-free;
- mutation is visible in the declaration;
- ownership transfer is visible in the declaration;
- callers do not need lifetime syntax;
- the model maps cleanly to noalias/access facts;
- it works for tiny copyable values and large affine resources;
- it generalizes well to methods, closures, FFI adapters, and kernels.

`consume(place)` is also defensible as a call-site marker for a named affine value passed to an `owned` parameter. It is verbose compared with Mojo's transfer sigil but far more legible in review and generated patches.

Do not require a transfer marker for places where the ownership change is already structurally obvious, such as return, field assembly, assignment to a new owner, or a fresh temporary. That avoids turning ordinary affine code into sigil noise.

### Open experiment: mutable call-site marker

There is one real ergonomic question:

```text
sort(items)
```

may mutate `items` when `sort` takes `mut`.

A possible alternative is:

```text
sort(mut items)
```

This makes every externally visible mutation explicit at the call site and may improve generated-code review. It also adds noise and interacts awkwardly with mutating method receivers (`items.sort()`).

Do not decide this by taste. Add corpus experiments and compare edit/readability error rates for humans and agents. The declaration-side `mut` contract is already sound.

## 2. Replace borrowed pseudo-types with dependent values

See `docs/research/dependent-values.md` for the detailed model.

Core decision:

- borrowing is an **access mode**, not a general user-visible type constructor;
- a reference that must survive as a value is an ordinary dependent type such as `Ref[T]` or `Span[T]`;
- dependency sets are inferred and carried by compiler metadata;
- arbitrary user-defined structs/enums can contain dependent values;
- concrete functions may return views depending on multiple inputs;
- opaque/protocol signatures can state a compact `from ...` contract when inference is unavailable.

This eliminates the current special-case boundary around `Str`/`Span` and avoids Rust-style lifetime parameters in ordinary source.

## 3. Make places and projections explicit in the semantic model

The compiler should reason in terms of **storage**, **places**, **accesses**, and **values**.

A place denotes a storage location/subobject. Examples:

```text
x
x.field
array[i]
box.value
ref_target
```

Operations on a place include:

- shared access;
- exclusive access;
- copy (only for `Copy` values);
- move/consume (only when ownership is available);
- assignment/initialization;
- projection to a subplace;
- formation of a dependent `Ref`/`MutRef`/`Span` value.

This gives one foundation for:

- field disjointness;
- mutable splitting;
- iterator element access;
- smart-pointer-like projections;
- FFI out-parameters;
- MMIO wrappers;
- pinning/nonmovable values later;
- in-place initialization;
- accelerator address spaces.

The source language does not need to expose a “place type.” It is an internal semantic category and diagnostic concept.

## 4. User-defined projections must not be permanently second-class

Rust's ongoing “Beyond the `&`” work exists because built-in references gained reborrow, projection, method-receiver, and initialization privileges that user smart pointers cannot reproduce cleanly.

Kero can avoid creating that legacy problem.

Required long-term capability:

- a library-defined view/reference wrapper can safely participate in reborrowing;
- a wrapper can project a field/subobject while preserving its additional invariant;
- the compiler can track the dependency/access relationship through the projection;
- a projection cannot smuggle arbitrary allocation/blocking/side effects behind field syntax without a declared contract.

Candidate mechanisms to prototype:

### A. Restricted projection protocols

Conceptually:

```text
protocol Project[T]:
    # yields shared target access tied to self

protocol ProjectMut[T]: Project[T]:
    # yields exclusive target access tied to mut self
```

Compiler support would verify dependency and reborrow rules.

### B. Yielding accessors

A declaration yields a place temporarily rather than returning a normal value. This resembles Hylo projections and Swift yielding accessors.

This could support wrappers that transform an access or execute cleanup after it ends.

Do not choose the spelling yet. Prototype semantics first against lock guards, pinned references, arena references, FFI wrappers, and MMIO.

## 5. Define strict raw-pointer provenance now

Kernel, FFI, allocators, and optimizer correctness all depend on a precise answer to “what is a pointer?”

Kero should not specify `RawPtr[T]` as merely an integer address with a type annotation.

At the abstract-machine level, a raw pointer carries at least:

- an address/offset representation;
- provenance identifying what storage authority it derives from;
- address-space information where relevant;
- alignment/type interpretation constraints;
- nullable state through `Optional[RawPtr[T]]` or an equivalent explicit nullable form.

### Separate addresses from pointers

Introduce a machine address integer concept distinct from a dereferenceable pointer.

Conceptually:

```text
RawPtr[T]
Addr
```

`Addr` is numeric and can be manipulated as an address. It carries no automatic right to dereference memory.

Pointer-to-address exposure is explicit. Address-to-pointer reconstruction is an unsafe operation with a provenance contract rather than ordinary integer casting.

This direction aligns Kero with strict-provenance work in Rust and remains compatible with CHERI-like capability hardware, where pointers contain meaningful authority beyond address bits.

### Physical and MMIO addresses

Do not make every normal pointer know about kernels.

`PhysAddr`, `VirtAddr`, `MmioPtr`, page-frame types, and register wrappers should normally be library/system types built over compiler-defined pointer/address-space primitives.

### Volatile is not atomic

Keep volatile load/store explicitly separate from atomics and synchronization. MMIO wrappers should build on unsafe volatile primitives, then expose safe typed register APIs where possible.

## 6. Add `@no_trap`

`@no_alloc` is already one of Kero's strongest ideas because it turns a cost promise into a verified transitive contract.

Generalize that philosophy one step further:

```text
@no_trap
fn irq_fast_path(...):
    ...
```

`@no_trap` means no execution path in the function or verified callees can reach a Kero trap source.

Potential trap sources include:

- bounds failure;
- integer overflow under checked arithmetic;
- infallible allocation failure;
- explicit `abort`/trap;
- failed assertions;
- invalid unwrap/expect-like operations;
- provider operations declared as potentially trapping.

A proof may eliminate a possible trap. An unchecked assertion does not count as a proof unless it is itself statically discharged.

Why this matters beyond kernels:

- real-time audio/DSP;
- embedded control loops;
- database/storage critical sections;
- allocator internals;
- FFI callbacks where abort is unacceptable;
- security-sensitive code;
- deterministic accelerator kernels.

Keep effect summaries internally richer than source syntax. The compiler can infer facts such as allocation, trap, unsafe/provider use, and later blocking/suspension, while source attributes express only verified promises users actually need.

Do not introduce a general algebraic effect type system unless real APIs prove the simpler summary/contract model insufficient.

## 7. Canonical syntax cleanup

Kero explicitly values canonicality. The current preview still has aliases that create avoidable parallel spellings.

Recommended cleanup before stabilization:

### Remove `Void`

Use only:

```text
()
```

for unit. Omit `-> ()` where natural.

`Void` adds no semantic information and creates a second signature spelling.

### Remove `!` as an alias for `Never`

Use:

```text
Never
```

The one-character spelling saves almost nothing in real programs and currently contributes to `!` carrying several unrelated roles.

### Remove `T!E`

Use only:

```text
Result[T, E]
```

Keep `?` for propagation.

`T!E` is concise but unusual, visually dense, and forces readers/tools to treat `!` as logical negation, bottom-type alias, and result-type constructor depending on grammar position. `Result[T, E]` is explicit and highly recognizable to humans and models.

### Optional syntax

`T?` is more defensible because optionality appears constantly and the notation is widely understood. Keep it as the canonical Optional type spelling unless corpus tests show that `Optional[T]` materially improves generated-code reliability.

Avoid supporting both as equally preferred spellings. Tooling may display the expanded semantic type without making source noncanonical.

### Keep generic/index brackets for now

The parser's neutral postfix `[...]` node is unusual internally but does not create two source meanings after name/type resolution. Switching to angle brackets introduces its own lexical/parser problems and visual noise.

Do not change this without evidence from formatter/LSP/error-recovery or agent-edit studies.

## 8. Promote associated types and borrowing iteration

Associated types are not merely abstraction polish once Kero has first-class dependent views.

They are important for:

- borrowing iterators;
- collection views;
- parsers/cursors;
- async stream-like abstractions later;
- device/storage-specific views;
- generic numeric layouts.

Move associated types ahead of dynamic dispatch and most metaprogramming work.

### Iteration should support borrowed elements

Do not lock the language into `Iterator[T]` where `T` must be owned/copied.

A borrowing iterator may yield:

- `Ref[Element]` tied to the collection;
- `MutRef[Element]` tied to exclusive iteration;
- a `Span[Element]` chunk;
- a scratch-backed span tied to the iterator until the next advance.

Ordinary `for` syntax can hide this protocol machinery while preserving zero-copy semantics.

For contiguous/numeric code, chunk-oriented iteration can improve bounds-check amortization, vectorization, cache use, and accelerator lowering.

## 9. Preserve the strong arithmetic/safety contract

Kero's existing choices are good:

- checked integer arithmetic traps in all ordinary optimization modes;
- wrapping/saturating/checked alternatives are explicit;
- safe indexing remains checked in release;
- backends may remove checks only with proof;
- strict IEEE behavior is the default;
- relaxed floating-point behavior should be scoped and explicit, not a global opaque compiler mode.

Add `@no_trap` so code that cannot tolerate a checked failure can prove that those failure paths are absent rather than disabling safety globally.

## 10. Freestanding should be a target capability, not a dialect

The kernel implications memo remains correct on this point. Kero's general-purpose scope should remain intact; freestanding work validates it rather than redefining it. fileciteturn23file0L5-L17

The systems track should establish:

- no mandatory libc/host runtime;
- no mandatory global allocator;
- explicit entry point;
- object/static-library output;
- linker/script/section control;
- explicit target triple/features/code model;
- deterministic no-unwind/trap behavior;
- allocator provider replacement;
- atomics/fences;
- volatile/MMIO;
- initialization-state primitives;
- assembly/intrinsics;
- stable C ABI.

These requirements apply equally to firmware, hypervisors, DSPs, NPUs, device kernels, and specialized runtimes. fileciteturn23file0L138-L160

## 11. Library capability layers

Use a capability-tiered standard library rather than feature flags that silently change source meaning.

Conceptually:

```text
kero.core
    language/runtime primitives
    no allocator requirement
    no OS requirement

kero.alloc
    owning allocation APIs
    allocator provider required

kero.platform
    filesystem/process/network/clock/etc.
```

The exact module names are not important. The invariant is that compiler-generated operations and core types cannot accidentally drag hosted dependencies into freestanding code. This follows the direction already identified in the kernel research. fileciteturn23file0L162-L181

## 12. Keep unsafe narrow, but make obligations machine-readable

`unsafe` should authorize only operations for which the compiler cannot prove a local low-level obligation. It must not switch off ordinary type, initialization, ownership, or borrow checking.

Each unsafe operation should emit a structured obligation such as:

- pointer is aligned for T;
- bytes are initialized as T;
- pointer provenance covers this access;
- no conflicting live access exists;
- length is within allocation bounds;
- foreign function satisfies declared ABI/ownership contract;
- raw view remains valid for dependency anchor X;
- projected regions are disjoint.

Tooling should be able to list unsafe obligations per function/module and trace which safe wrapper claims to discharge them.

This is especially useful for agent-led review: a model can inspect a finite proof ledger instead of searching arbitrary source for every possible unsafe invariant.

## 13. Build a semantic abstract machine before low-level stabilization

Create a normative/research abstract-machine document defining:

- storage objects and lifetime;
- initialization state;
- ownership state;
- places/subobjects;
- shared/exclusive accesses;
- dependency anchors/sets;
- moves and deterministic destruction;
- raw pointer provenance;
- address exposure/reconstruction;
- volatile accesses;
- atomic accesses/memory order;
- traps and cleanup guarantees;
- function-call evaluation order;
- foreign boundary assumptions.

The compiler implementation may use different internal data structures. The purpose is to ensure Kero semantics do not become “whatever LLVM happens to accept.”

KIR should encode or derive the semantic facts needed to prevent backends from invalidating these guarantees.

## 14. Agent ergonomics belongs primarily in the compiler interface

Do not create an agent-only language dialect.

Models improve significantly when generation/repair is constrained by compiler/test feedback. A new language also begins with almost no pretrained corpus, so Kero needs unusually good machine interfaces and canonical examples.

Required compiler/tooling surface:

### Stable structured diagnostics

Every diagnostic should have:

- stable code;
- primary span;
- secondary causal spans;
- semantic facts (types, access mode, owner/dependency, expected/actual);
- one or more structured repair actions where safe;
- human explanation generated from the same facts.

### Semantic query mode

A tool/API should answer queries such as:

- type of expression;
- ownership/access mode;
- inferred result dependencies;
- effect summary;
- protocol selection;
- allocation sites;
- drop order;
- unsafe obligations;
- KIR/source mapping;
- target/provider requirements.

### Canonical formatter

There should be exactly one formatter output for ordinary source. This is valuable for humans and dramatically reduces generated-edit entropy.

### Parse/check partial programs

The compiler/LSP should recover structurally from incomplete edits and still provide local type/name/grammar diagnostics when possible.

### Machine-readable grammar/schema

Publish enough grammar and semantic schema to support constrained decoding/tool-driven generation without baking model-specific features into Kero syntax.

### Build a corpus deliberately

Every accepted language feature should ship with:

- positive examples;
- negative examples;
- repair examples;
- diagnostics;
- before/after refactors;
- generated KIR snippets for cost-sensitive cases.

This corpus becomes both conformance evidence and training/context material for coding agents.

## 15. What not to add yet

Even with freedom to redesign, avoid expanding Kero into a maximal language.

Do not add without workload evidence:

- arbitrary lifetime variables in ordinary APIs;
- full algebraic effect handlers;
- implicit reference counting;
- implicit heap promotion;
- GC as a language assumption;
- unrestricted operator definition;
- implicit dynamic dispatch;
- general runtime reflection;
- C++-style implicit conversions;
- global fast-math;
- release modes that disable safe checks;
- kernel-specific pointer types in ordinary application code;
- async-by-default functions;
- detached tasks as the normal concurrency primitive;
- macro/metaprogramming systems before normal generics/const facilities prove insufficient.

## 16. Recommended implementation/design order

### Phase A — semantic nucleus

1. write the abstract-machine model;
2. implement dependency sets and flow-sensitive accesses;
3. implement `Ref` / `MutRef` / `Span` / `MutSpan`;
4. allow arbitrary aggregates containing dependent values;
5. infer cross-function result dependencies;
6. add explicit opaque `from` contracts;
7. remove compiler-special stored-view exceptions.

### Phase B — syntax cleanup

1. remove `borrow T` return/type syntax;
2. remove `Void`;
3. remove `!` as `Never` alias;
4. remove `T!E`, keeping `Result[T, E]` + `?`;
5. choose reference-formation spelling from corpus tests;
6. decide whether mutable call-site markers materially help.

### Phase C — low-level semantic hardening

1. strict raw-pointer provenance;
2. address/address-space model;
3. `@no_trap`;
4. `MaybeUninit`/placement initialization contract;
5. freestanding output/build contract;
6. C ABI/layout/no-unwind;
7. volatile/MMIO;
8. atomics and memory model;
9. assembly/intrinsics.

### Phase D — abstraction completeness

1. associated types;
2. borrowing/chunk iteration;
3. user-defined projection/reborrow prototype;
4. explicit shared ownership;
5. allocator providers/regions where workloads justify them.

### Phase E — concurrency/hardware

Continue the existing structured concurrency and algorithm/placement/schedule directions, rebuilt on the same dependency/access model rather than introducing a separate borrow system for async/device code.

## 17. Acceptance workloads

Before calling the core design stable, require one language model to cover all of these cleanly:

- parser/compiler AST with source slices and mutable traversal;
- database page/cache views;
- lock-free/atomic structure;
- FFI wrapper around C ownership/out-pointers/callbacks;
- packet parser with zero-copy slices;
- matrix/tensor strided views;
- real-time DSP callback under `@no_alloc @no_trap`;
- arena-allocated graph with dependent node references;
- `Shared[T]` temporary borrows without per-borrow RC;
- borrowing iterator over affine elements;
- boot/serial/page allocator kernel probes;
- x86-64 and AArch64 atomics/interrupt support;
- SIMD/data-parallel numeric loop;
- accelerator/device address-space example;
- normal CLI/server application code.

For each, measure against Rust and Mojo where comparable:

- source annotations;
- checker-driven restructuring;
- number of explicit clones/copies;
- allocation/RC operations;
- generated hot-loop assembly;
- compile/check latency;
- diagnostic repair success by coding agents;
- human review clarity.

## Bottom line

The largest useful redesign is **not** a wholesale syntax rewrite. It is replacing Kero's provisional special-case borrowing boundary with a general semantic model of places, accesses, dependencies, and first-class dependent view values.

That gives Kero a credible path to be easier than Rust without giving up Rust-class safety or zero-cost systems abstractions.

The most important syntax changes are cleanup consequences of that semantic reset:

- remove `borrow T` as a public reference type;
- make `Ref`/`MutRef`/`Span`/`MutSpan` the composable view vocabulary;
- remove redundant `Void`, `!`/`Never`, and `T!E` aliases;
- reserve explicit dependency syntax for opaque boundaries, not everyday code.

Everything else should be judged against representative programs rather than preserved because it already exists or replaced merely because Kero is unstable.
