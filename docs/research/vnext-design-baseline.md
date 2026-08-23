# Kero vNext design baseline

Status: **active greenfield design baseline**.

Kero is still unstable. Compatibility with the current preview is not a design
constraint. This document records the target direction after a broad review of
production systems languages, newer ownership work, and research languages. If
an older research note conflicts with this file, this file is the current
working decision unless a newer focused document says otherwise.

The existing normative v0 specifications remain useful implementation snapshots,
not promises that the final language must preserve their surface or semantics.

## Design target

Kero should be a general-purpose native language whose ordinary safe code has:

- Rust-class static memory safety without Rust-style lifetime syntax as the
  everyday abstraction mechanism;
- deterministic resource management without mandatory GC or implicit reference
  counting;
- predictable allocation, dispatch, synchronization, and failure costs;
- safe semantics that do not weaken merely because optimization is enabled;
- first-class support for zero-copy systems abstractions without privileging a
  small set of compiler-owned reference types;
- direct use from applications down through kernels, firmware, runtimes, FFI,
  networking, databases, DSP, HPC, and accelerator software;
- one canonical source language for human-written, hybrid, and agent-written
  code;
- a compiler that exposes machine-readable ownership, effect, diagnostic, and
  lowering facts rather than requiring tools to reverse-engineer source;
- a small enough semantic nucleus that the language can be specified,
  fuzzed, interpreted, and eventually formally modeled.

The target is not “Rust with nicer syntax”, “Swift without ARC”, “Zig with a
borrow checker”, or “Mojo without MAX”. Those languages each demonstrate useful
ideas and useful failure modes.

## Cross-language lessons

### Rust

Keep the strong parts: affine resources, deterministic cleanup, explicit
`Result`, exhaustive algebraic data types, zero-cost static abstraction,
strong unsafe boundaries, and an ecosystem culture that treats memory safety as
a language property.

Avoid inheriting accidental historical constraints. Rust is now actively
working on Polonius, user-defined reborrowing and field projection, in-place
initialization, immobile types as a type property instead of `Pin`, guaranteed
destructors instead of universally safe `mem::forget`, unsafe fields, a
replacement trait solver, trait-evolution mechanisms, and a sound subset of
specialization. These are signals that Kero should solve those abstraction
boundaries before stabilizing them.

### Swift

Keep value-oriented APIs, concise ownership conventions, explicit
borrowing/consuming boundaries, nonescapable views, first-class `Ref` and
`MutableRef`, direct-style async calls, and structured concurrency.

Avoid making implicit reference counting, existential boxing, dynamic
exclusivity, resilient ABI metadata, or type-checker-heavy overload resolution
the default cost model. Kero should make shared ownership, type erasure, and
binary resilience explicit choices.

### Go

Keep the preference for a small language, deterministic imports, name-based
method clarity, fast tooling, and rejection of general overload resolution.

Do not adopt mandatory GC, mandatory runtime scheduling, weak resource
ownership, or the absence of algebraic data types and expressive static
abstraction needed for systems work.

### Zig

Keep explicit allocation, excellent C interoperability, target-aware builds,
plain data-oriented APIs, and the idea that compile-time programming should use
normal language concepts where possible.

Do not let build mode disable language safety guarantees. Do not make
compile-time duck typing and arbitrary compile-time execution the only generic
or metaprogramming model. Kero should prefer checked generics and a deterministic
compile-time environment.

### C and C++

Keep native interoperability, predictable layout when explicitly requested,
RAII-style deterministic cleanup, direct hardware access, and the useful C++17
insight that a returned value can be constructed directly in its final result
place rather than conceptually moved through temporaries.

Avoid implicit conversions, overload/ADL/template lookup complexity, pervasive
undefined behavior, unspecified ownership, hidden coroutine allocation,
exception unwinding across arbitrary frames, and ABI promises attached to
ordinary source types.

### Mojo

Keep inferred provenance/origin ideas, ownership-oriented calls, MLIR-based
hardware lowering, and strong compile-time specialization opportunities.

Kero must own its source semantics, abstract machine, KIR, and stable compiler
interfaces. Mojo/MAX/KGEN can be excellent providers without becoming semantic
requirements.

### Hylo

Keep the distinction between values and projections/accesses. Mutable value
semantics and user-defined projections show that zero-copy access does not
require making lifetime parameters normal source vocabulary.

### Austral, Move, SPARK, and Pony

Austral and Move show the value of treating resource operations as explicit
capabilities/abilities. SPARK demonstrates the verification benefit of the
“one read-write or many read-only” ownership invariant. Pony demonstrates how
strong alias capabilities can eliminate data races, but also demonstrates the
cognitive cost of making a large reference-capability lattice ordinary type
syntax.

Kero should use a **small operational capability set**, not a pervasive
six-mode reference vocabulary.

### Koka, Effekt, OCaml, Verona, Cyclone, Vale, Low*, and verification languages

Koka and Effekt show powerful effect/capture abstractions; OCaml shows that
effect handlers have concrete runtime/control-stack semantics. Verona and
Cyclone provide useful region/ownership ideas. Vale explores more flexible
runtime-checked references. Low* demonstrates that proof-rich low-level source
can erase to predictable native code.

These are research inputs, not reasons to import every mechanism into ordinary
Kero. Kero should preserve optional paths to regions, verification, and richer
effects without making them prerequisites for normal application or kernel
code.

## 1. Values, ownership, access, and dependencies

Kero's core memory model has three distinct layers:

1. **owned values** — ordinary values with one current owner when affine;
2. **temporary accesses** — shared read access by default and `mut` exclusive
   access, tracked by the checker but not represented by lifetime parameters;
3. **dependent view values** — first-class zero-cost values such as `Ref[T]`,
   `MutRef[T]`, `Span[T]`, and `MutSpan[T]` whose validity depends on one or
   more storage anchors.

The compiler tracks dependency/provenance sets structurally through arbitrary
user-defined structs, enums, tuples, results, optionals, closures, and generic
containers. `Str` and `Span` are not privileged exceptions.

Ordinary public source should not contain Rust-style lifetime variables or Mojo
origin variables. A public dependency relation is inferred when unique and
recorded in interface metadata. Rare genuinely ambiguous/opaque APIs may state
a finite source dependency explicitly.

The checker is flow-sensitive and place-aware. It understands field projection,
last use, reborrowing, and proven disjointness. Compiler complexity should be
spent reducing source restructuring rather than externalizing proof machinery
onto every caller.

## 2. Operational type capabilities

Kero should separate operations that many languages conflate under “move”.
Ownership transfer and physical relocation are different facts.

The initial capability vocabulary should remain small:

- **`Copy`** — the value may be implicitly duplicated. `Copy` implies trivial
  duplication semantics and no unique resource obligation.
- **`Relocatable`** (working name) — an existing object may change physical
  address while preserving its meaning. Most ordinary values have this
  capability; self-referential/intrusive/registered objects may opt out.
- **`Discard`** (working name) — an owned value may be ended implicitly at a
  normal scope boundary by performing its deterministic destruction. Types
  that require an explicit protocol action may opt out and become selectively
  linear.
- **`Send` / `Sync`** — later concurrency capabilities for cross-executor
  ownership transfer and concurrent shared access.

Names and surface spelling remain open, but the semantic distinctions should
not.

### Capability-neutral generics

A generic type parameter does **not** silently imply `Copy`, `Relocatable`,
`Discard`, `Send`, `Sync`, or a future `Sized`-like capability. Generic code
states only the operations it actually requires.

This is deliberately different from designs where a new implicit default bound
later becomes a source-compatibility trap. The compiler may infer a missing
capability requirement inside an unpublished/local generic and offer a fix-it,
but it never silently changes a public signature.

### Ownership transfer does not require relocation

Passing `owned T`, returning `T`, or moving ownership into another aggregate is
a semantic ownership transfer. The implementation may pass a hidden result
place or address instead of relocating the object. Therefore a non-relocatable
value is still an ordinary owned value; it is not trapped behind a `Pin`
wrapper.

Operations that actually require address change must require `Relocatable`.

### No safe universal `forget`

Kero must not provide a safe operation equivalent to Rust's universal
`mem::forget`. Safe code can transfer ownership, explicitly consume a value, or
allow an implicitly discardable value to be destroyed. It cannot silently
erase a cleanup/lifetime obligation.

This allows library abstractions to rely on deterministic finalization on every
normal safe lifetime end. It also enables scoped borrowing/concurrency patterns
that are impossible if arbitrary safe leakage is permitted.

Deliberately abandoning an object to raw/foreign/immortal storage must cross an
explicit audited boundary and preserve any dependent-value obligations.

## 3. Result-place and in-place initialization

Kero should make **result places** semantic rather than treating copy elision as
an optional optimization.

Conceptually, an expression that produces `T` initializes a destination place.
For example:

```text
let session = Session.new(...)
```

may construct `Session` directly in `session`'s storage. Returning `T` may
construct directly in the caller-provided result place. No intermediate `T`
needs to exist and no `Relocatable` capability is required merely because a
function returns a value.

This is required for:

- self-referential and intrusive data structures;
- async/runtime frames with stable addresses;
- DMA or registered-I/O objects;
- kernel structures linked into intrusive lists;
- placement into arenas, slabs, containers, and foreign storage;
- large values where unnecessary moves are undesirable;
- fallible initialization of storage supplied by the caller.

The compiler/KIR should model initialization state and result places directly.
`Box.new`, container emplacement, and later allocator-provider APIs should
construct into final storage rather than construct-then-move by convention.

An explicit `Uninit[T]`/`MaybeUninit[T]`-like primitive is still needed for low
level storage and FFI, but ordinary constructors should not require it.

## 4. Initialization state, valid values, and bytes

The abstract machine must distinguish storage from a valid value of `T`.

- Safe ordinary values are always initialized and valid for their type.
- Uninitialized storage exists only behind explicit initialization-state
  primitives or unsafe/raw storage operations.
- Padding is not ordinary semantic data and may be uninitialized.
- Reading an invalid discriminant, invalid boolean/reference representation, or
  otherwise invalid `T` as a `T` is not a recoverable safe operation.
- Raw bytes do not automatically constitute a value merely because size and
  alignment match.

Kero should not make generic `transmute` the normal bridge between types.
Checked/unsafe layout APIs should state exactly which representation property is
required.

Two useful library/compiler-verified capabilities should be investigated:

- `Zeroable`: the all-zero representation is a valid value;
- `PlainData`: every bit pattern is valid, representation contains no hidden
  ownership/provenance, deterministic byte access is meaningful, and padding is
  absent or explicitly normalized.

Prefer compiler-verified derivation. An unsafe manual conformance is an audited
representation promise.

## 5. Destruction

Kero keeps deterministic destruction but should improve on historical RAII
models.

### Normal exits

On every normal safe end of lifetime, an implicitly discardable live owned
value is destroyed exactly once unless ownership was transferred. Typed errors,
`None` propagation, normal returns, and structured cancellation epilogues are
normal cleanup paths. A terminal trap/abort still makes no cleanup guarantee.

### Destruction order

Locals are destroyed in reverse initialization order. Aggregate fields should
also default to reverse initialization/declaration order so later components can
safely depend on earlier components during cleanup. The rule is part of the
language, not a backend choice.

### Destructors may consume fields

A custom destructor should receive a destructing mutable place. It may mutate
or consume fields, but cannot move/resurrect `self` as a whole. Any fields still
initialized when the destructor finishes are destroyed automatically in the
normal order.

This provides explicit cleanup sequencing without `ManuallyDrop`-style wrappers
or double-destruction traps.

FFI wrappers that delegate destruction entirely to a foreign destructor need an
explicit unsafe “foreign drop owns recursive destruction” contract; ordinary
fields must never also be destroyed by Kero in that case.

### No asynchronous destructor

`Drop` remains synchronous and non-fallible. Cleanup that can suspend, block for
unbounded time, or fail is explicit control flow or a structured async-scope
epilogue. Kero should not reproduce the interaction complexity of adding async
Drop after ordinary destruction semantics have stabilized.

## 6. Unsafe code and invariant-bearing fields

`unsafe` means the programmer/library is proving a local property the compiler
cannot prove. It does not disable normal type, initialization, ownership, or
borrow checking.

Kero should support **invariant-bearing fields** (surface spelling open). If
mutating or replacing a field can violate a safety invariant relied on by
unsafe code, the type author can mark that field as safety-sensitive. Operations
that may invalidate it require an unsafe context even inside otherwise safe
methods.

This makes unsafe auditing local: reviewers can inspect unsafe constructors,
unsafe field mutations, unsafe protocol conformances, and unsafe operations
instead of searching every safe assignment in a module for a hidden invariant
break.

Unsafe operations and wrappers should have machine-readable obligation IDs and
source-linked safety documentation.

## 7. Raw pointers, provenance, and hardware capabilities

Kero's pointer abstract machine must distinguish an address from authority to
dereference storage.

`RawPtr[T]` carries provenance/permission information in the language model even
when conventional hardware represents it as a machine address. Integer `Addr`
values do not acquire pointer provenance merely by having the same numeric
bits.

Unsafe pointer APIs must define:

- address extraction and exposed-address reconstruction;
- provenance preservation/loss;
- bounds and one-past rules;
- alignment;
- initialized/valid typed access;
- pointer arithmetic;
- alias/access permissions;
- address spaces;
- volatile and atomic distinctions;
- FFI provenance transfer.

The model should lower efficiently on conventional hardware while remaining
compatible with CHERI-style tagged/bounded capabilities. Kero source must not
bake “pointer == integer” into semantics.

## 8. Optional dynamic checking and sanitizers

Static safe semantics remain the contract, but Kero should exploit KIR's
ownership/dependency facts to provide optional instrumented builds:

- borrow/exclusivity sanitizer;
- pointer provenance sanitizer;
- initialization/validity sanitizer;
- address/thread/memory sanitizers where the backend supports them;
- unsafe-obligation tracing across FFI boundaries.

Instrumentation strengthens debugging evidence; disabling it never weakens the
safe-language guarantee.

## 9. Generics and protocols

Kero uses **checked generics only** as the ordinary source model.

A generic body is type-checked once against its declared protocol/capability
requirements. Instantiation must not discover new body requirements through
late duck typing. This gives local diagnostics, bounded compiler behavior, and
stable public contracts.

### Associated types

Associated types should be promoted earlier than in the old roadmap. They are
needed for borrowing iteration, collections, numeric abstractions, parser
cursors, device APIs, and zero-copy views without exploding protocol parameter
lists.

### Coherence

For a given protocol and type there is one conformance independent of which
modules happen to be imported. Kero should use an orphan/coherence rule rather
than contextual instance search.

The initial simple rule should be conservative: ordinary conformances are
owned by the module/package defining either the protocol or the nominal type.
A third party that needs a different conformance uses a transparent/newtype
wrapper.

Conditional conformances are permitted when coherence remains mechanically
provable. Broad blanket conformances are API/semver-significant and should be
restricted until their evolution rules are proven.

### No general semantic specialization

Kero should not initially support overlapping protocol implementations whose
selected behavior changes because a “more specialized” implementation becomes
visible. Rust's long-running specialization work and Haskell-style overlap are
warnings here.

The optimizer may specialize a checked generic for concrete types without
changing semantics. Explicit concrete overloads/wrappers are separate named
APIs, not hidden implementation selection.

### Static dispatch remains predictable

A protocol-constrained generic call is statically resolved. The compiler may
monomorphize, inline, deduplicate identical code, or use another representation
that preserves the same direct-call cost contract. It must not silently replace
a static call with runtime witness-table dispatch merely to reduce code size.

If users want runtime type erasure, they request it explicitly.

## 10. Explicit dynamic dispatch and type erasure

Kero should separate static protocols from runtime existentials.

Working conceptual forms:

```text
DynRef[P]     # borrowed erased reference: data pointer + witness/table data
DynMut[P]     # exclusive erased reference
DynBox[P]     # owning erased value; allocation/inline-storage policy explicit
```

Exact names are open. Required properties are not:

- creating dynamic dispatch is source-visible;
- borrowing erasure does not allocate;
- owning erasure never silently inserts RC;
- any allocation/inline-buffer decision is part of the constructor/type's cost
  contract;
- dynamic method calls are identifiable in KIR and tooling.

Kero does not have class inheritance as a second polymorphism system. Nominal
values + composition + protocols + explicit existentials are enough unless real
workloads demonstrate otherwise.

## 11. Inference, conversions, and overload resolution

Kero should deliberately keep the type solver local and predictable.

### Inference

- infer local variable types from initializers;
- infer generic arguments from explicit call operands and expected type when
  there is one mechanically unique solution;
- require explicit public declaration boundaries;
- reject ambiguity rather than scoring guesses;
- avoid whole-program constraint search.

### No general free-function overload sets

A lexical namespace should not contain multiple unrelated functions whose
meaning is selected by a global type-scoring algorithm. Methods may reuse names
across different receiver types because receiver lookup establishes the
namespace. A single receiver/type scope should also prefer unique callable
names over overload sets.

Named/default arguments and distinct constructor names cover most ergonomic
cases without importing C++/Swift/Kotlin overload complexity.

FFI binding generators may expose foreign overloads through deterministic Kero
renaming/adapters rather than changing Kero's core lookup rules.

### Conversions

Kero should strongly prefer explicit conversions. Numeric literals may be
contextually typed, but ordinary runtime values should not participate in
C/C++-style promotion chains. User-defined implicit conversions are rejected.

Lossless convenience conversions can be reconsidered only if they have one
unambiguous rule and cannot affect overload/generic selection.

## 12. Error and trap model

Keep typed value-based recovery:

```text
Result[T, E]
Optional[T]
```

`?` is concise structured propagation. `Result`/`Optional` are must-use.
`From[E]`-style error conversion is coherent and applies at explicit propagation
sites, not as a general implicit conversion system.

Remove compact `T!E` result-type punctuation from the target syntax; it is not
worth another meaning of `!`.

No portable exceptions or stack unwinding. Foreign exceptions/panics must be
contained by adapters.

Traps indicate violated programmer/runtime safety conditions and terminate
according to the selected platform policy. They do not unwind or guarantee
cleanup.

## 13. Operational effects, not a general effect calculus

Kero should compute a closed set of compiler facts such as:

- may allocate / verified `@no_alloc`;
- may trap / verified `@no_trap`;
- may block / verified `@no_block` where concurrency makes this meaningful;
- may suspend (`async`);
- crosses provider/foreign boundaries;
- contains locally audited unsafe operations.

Expose **negative guarantees** in source when callers materially depend on
them. Infer the rest and make them queryable through compiler metadata.

Do not introduce general algebraic effect rows/handlers into ordinary Kero now.
Resumable effects interact with borrows, deterministic cleanup, async frames,
and low-level control flow and introduce a runtime/continuation model of their
own. Revisit only if repeated real workloads cannot be expressed cleanly with
ordinary values, protocols, and structured control flow.

Authority/capabilities remain ordinary typed values, not type-directed implicit
provider search.

## 14. Direct-style asynchronous functions

The previous “calling an async function creates a cold `Task`” model should be
replaced.

An async call runs **inside the current task** and is sequential with its
caller:

```text
let response = await fetch(url)?
```

`fetch` begins as part of the current task; `await` marks a point where that task
may suspend. Calling an async function does not itself create a child task or a
first-class future value.

Concurrency is separate and explicit. A spelling such as `spawn let` is
preferred over `async let` because it says what happens:

```text
spawn let users = fetch_users()
spawn let orders = fetch_orders()
let report = combine(await users?, await orders?)
```

Task groups provide dynamic structured fan-out.

### Why

This avoids making every async call construct a future object, avoids exposing a
`Future`/`Pin`-like protocol as the central async abstraction, and keeps
sequential suspension distinct from concurrent execution. It also gives the
compiler freedom to lay out same-task continuation frames directly.

### Allocation

A statically known same-task async call should require no owning heap allocation.
The compiler may use caller/result/frame storage. `@no_alloc` must prove the
entire async path, including frame creation.

Explicitly spawned/escaping tasks may allocate unless a scoped/static frame
strategy proves otherwise; that cost is reported and `try_spawn`-like forms can
recover allocation failure.

Dynamic erased async calls that cannot expose a statically sized frame require
an explicit erased/task representation or caller-provided storage. They may not
hide allocation behind ordinary `await`.

### Structured lifetime

Safe Kero has no detached-task-by-default escape hatch. `spawn let` and
`TaskGroup` children end before their owning scope ends. Long-lived services use
an explicitly owned `Supervisor`/`ServiceGroup`-like runtime abstraction whose
lifetime is itself owned and shut down.

Cancellation is cooperative and typed/explicit at observation points. No
asynchronous stack killing.

Async cleanup is a language-generated structured scope epilogue, not `Drop`.

## 15. Concurrency and memory model

Keep the useful current direction:

- `Send` controls owned transfer across executor/thread domains;
- `Sync` controls concurrent shared access;
- channels transfer ownership;
- safe ordinary code is data-race-free;
- shared mutation uses explicit synchronization/interior-mutability types;
- mutex access is scoped and cannot suspend while holding a normal mutex;
- atomics require an explicit memory order; there is no default order;
- volatile MMIO is not atomic synchronization;
- CPU parallelism is separate from async I/O concurrency.

Do not copy Pony's full reference-capability lattice into everyday Kero types.
Isolation/region ideas can be library abstractions over owned graphs later.

## 16. Compile-time programming and reflection

Kero should not make arbitrary AST rewriting the first answer to missing
language features.

Layer capabilities in this order:

1. const expressions and const generic values;
2. deterministic typed compile-time functions operating on values;
3. privacy-preserving structural type descriptors/reflection;
4. compiler-verified derives for common structural protocols;
5. only later, evidence-gated syntax generation/macros.

Compile-time execution uses a versioned interpreter/KIR subset. It has explicit
resource limits and no ambient filesystem, environment, clock, process, or
network access.

Reflection exposes stable semantic descriptors, not compiler-private AST nodes,
and obeys module privacy. It should initially **inspect** types rather than allow
arbitrary creation of new compiler types from mutable AST data.

If procedural macros/plugins are eventually necessary, run them behind a
sandboxed, capability-declared boundary with:

- a hygienic/versioned syntax API;
- explicit declared inputs and generated outputs;
- no ambient network or host-filesystem authority;
- CPU/memory/time limits;
- deterministic caching keys;
- structured diagnostics instead of panic/stdout protocols.

## 17. Package/build system is part of language security

Kero should avoid inheriting unrestricted `build.rs`-style host execution.

Normal builds are hermetic after dependency acquisition:

- the lockfile selects exact immutable package revisions/content hashes;
- network fetching is a separate dependency-resolution/acquisition phase;
- compilation has no ambient network access;
- environment variables and host files affect a build only when declared;
- generated files live in declared outputs;
- external tools are explicit build actions with declared capabilities;
- compiler, target, provider, and build-policy versions are inputs to the
  reproducibility hash;
- build actions are sandboxable and cacheable.

### Conditional package features

Do not silently union arbitrary dependency features in a way that changes one
package because an unrelated transitive consumer requested another feature.

Prefer modules and explicit dependency APIs over feature proliferation. Where
conditional package configuration is necessary, the selected configuration is
part of the package instance identity. The resolver either builds distinct
compatible instances or diagnoses an identity/API conflict; it does not silently
merge semantic configurations. A package may explicitly mark purely additive
features as safely unifiable.

Public dependency/configuration identity is reflected in API metadata so two
nominally equal exported types cannot accidentally come from incompatible
package instances.

## 18. ABI, layout, and library evolution

Do not promise a stable native Kero ABI for ordinary packages early.

Separate three concepts:

1. **source/package API compatibility**;
2. **version-locked Kero package optimization boundaries**;
3. **explicit stable binary/foreign ABI boundaries**.

Ordinary Kero types have compiler-owned optimized layout. Layout, field offsets,
and enum encoding are not public contracts unless explicitly requested.

Stable interoperability starts with C ABI plus explicit fixed-width types,
layout/alignment annotations, no-unwind contracts, callbacks, symbols, and
foreign ownership rules.

A future resilient native ABI, if workloads require one, is opt-in and allowed
to carry an explicit performance cost. Do not tax every package with Swift-like
resilience metadata merely in case it will someday be separately upgraded.

### Enum evolution

Normal enums are closed and exhaustively matched. A library/FFI boundary that
needs future unknown cases uses an explicit open/non-exhaustive enum contract.
Open enums require a fallback/unknown case at exhaustive consumers and a stable
representation policy if they cross a stable binary boundary.

## 19. Allocation and memory domains

Ordinary ownership does not encode a heap choice in the type system. Allocating
constructors are source-visible and effect-visible.

The hosted baseline can use a runtime-selected allocator. Later systems profiles
introduce typed allocator providers without changing ordinary ownership rules.

Arenas/regions are later library/provider abstractions. Views into an arena reuse
Kero's dependency-anchor model; no second lifetime syntax is introduced.

Shared ownership is explicit (`Shared[T]`/`Weak[T]` or equivalent) and therefore
makes RC semantics visible. The compiler may eliminate redundant retain/release
operations but cannot introduce RC as hidden source semantics.

No mandatory tracing GC. An explicit GC-managed arena/domain can be explored as
a library/runtime feature for workloads that genuinely benefit from it without
changing the core language.

## 20. Numeric and safety semantics

Safe behavior is invariant across optimization profiles.

- safe indexing remains bounds-checked unless a proof removes the check;
- ordinary integer overflow traps in all profiles;
- wrapping/saturating/checked arithmetic is explicit;
- division-by-zero and invalid shifts have one defined trap rule;
- no implicit numeric truthiness;
- strict IEEE floating-point behavior is the default;
- reassociation/FMA/flush-to-zero/finite-only assumptions require an explicit
  relaxed numeric policy;
- build mode cannot silently convert a safety check into undefined behavior.

This intentionally rejects Zig-style `ReleaseFast` safety weakening.

## 21. Capability-oriented standard library

Filesystem, networking, randomness, clocks, processes, devices, and similar
ambient authority should be represented by explicit typed handles at meaningful
program boundaries.

This does not mean every leaf function needs dozens of parameters: an
application/runtime context can own services and pass narrower handles where
needed. But a library cannot silently gain filesystem/network authority merely
because it was imported.

This improves testing, sandboxing, server isolation, plugin safety, and agent-run
code without requiring a heavyweight capability type lattice.

Allocation is the deliberate hosted exception and is still visible in effect
metadata; freestanding/`@no_alloc` code removes even that ambient authority.

## 22. Verification-ready without proof-heavy ordinary syntax

Kero should not require dependent/refinement proof terms for ordinary code.
However, the language and KIR should preserve enough structure for optional
verification tooling to add erased specifications later:

- `requires` / `ensures` contracts;
- frame/read/write sets;
- loop/type invariants;
- ghost state;
- arithmetic/termination proofs;
- unsafe-wrapper proof obligations.

Proof/specification code has no runtime representation unless explicitly chosen.
This follows the useful Low*/SPARK/Dafny lesson: verification can be deep without
making all programmers live in a theorem prover.

## 23. Formal and executable semantics

Kero should specify its abstract machine before ecosystem scale makes undefined
corners expensive.

At minimum define:

- storage/object/value lifetime;
- places and projections;
- ownership transfer versus physical relocation;
- initialization and valid representations;
- dependency/provenance sets;
- alias/access rules;
- raw pointer provenance;
- destruction and partial destruction;
- traps versus normal failure;
- atomics/happens-before and volatile access;
- FFI boundaries;
- observable evaluation order.

The reference KIR interpreter should act as an executable semantic oracle for
its supported subset. Native and alternate backends are differential-tested
against it.

The long-term goal should include a small formal model of the ownership,
initialization, dependency, and memory rules rather than relying only on
implementation behavior.

## 24. Agent-oriented compiler interface

Humans and agents use the same language. Agent advantage comes from tools.

The compiler/toolchain should expose stable structured APIs for:

- parser/grammar schema and expected-token queries;
- canonical formatting;
- type and protocol candidate queries;
- ownership/dependency/provenance facts;
- allocation/trap/block/suspend effects;
- unsafe obligations;
- symbol/reference graphs;
- KIR/lowering/source maps;
- stable diagnostic codes;
- structured fix-its expressed as source edits;
- partial/incomplete-program checking;
- test/fuzz/benchmark results in machine-readable form.

Research on low/no-resource languages shows that corpus scarcity substantially
hurts generated code, while compiler/static-analysis feedback and type-constrained
generation materially improve repair and compilation success. Kero should
therefore publish a large canonical conformance corpus, negative tests, and
error-to-repair examples alongside the specification as early as possible.

Do not create an agent-only dialect or syntax that humans do not review.

## 25. Deliberate non-features

Unless new evidence overturns them, Kero should **not** add these as ordinary
core mechanisms:

- class inheritance;
- garbage collection as the default ownership model;
- implicit reference counting;
- user-visible lifetime parameters in ordinary APIs;
- a Pony-scale reference-capability lattice;
- arbitrary implicit conversions;
- general free-function overload resolution;
- SFINAE/template duck typing for normal generics;
- incoherent/context-dependent protocol instances;
- general overlapping specialization;
- implicit dynamic dispatch/boxing;
- exception unwinding;
- algebraic effect handlers as the ordinary effect model;
- arbitrary unsandboxed AST procedural macros;
- unrestricted build scripts with host authority;
- optimization profiles that weaken safe semantics;
- a stable native ABI for every normal type;
- kernel-specific syntax in the general language.

## 26. Acceptance gates

A design is not accepted merely because a small example compiles. Before the
vNext semantics replace the preview contract, require representative workloads
that exercise composition.

### Memory and abstraction

- mutable parser/AST with nested ADTs and views;
- user-defined matrix/tensor views;
- multi-source zero-copy parser/database/network pipeline;
- move-only and non-relocatable resources;
- intrusive linked kernel/runtime object;
- fallible in-place initialization;
- partial destructor consumption;
- FFI out-parameter and foreign destructor wrapper;
- raw pointer + strict provenance tests;
- optional borrow/provenance sanitizer tests.

### Generics and libraries

- borrowing iterator over non-`Copy` elements;
- associated-type-heavy collection protocol;
- coherent conditional conformance graph;
- newtype/orphan workaround;
- explicit dynamic borrowed and owning existential;
- generic code-size/performance comparison against Rust/C++/Swift;
- API-evolution tests for capabilities and protocols.

### Async/concurrency

- same-task nested awaits with zero owning allocation;
- `@no_alloc` async path;
- `spawn let` fan-out;
- task group error/cancellation cleanup;
- non-`Send` executor-local work;
- channels transferring affine resources;
- mutex no-suspend enforcement;
- atomics litmus tests on x86-64 and AArch64;
- long-lived supervised service shutdown.

### Systems/freestanding

Retain the K0–K7 systems readiness track: freestanding object, boot/MMIO,
memory, CPU control, FFI, architecture parity, generated-code inspection, and
debugging. The kernel remains a demanding validation workload, not the language
identity.

### Tooling and agents

For each core workload measure:

- source annotations and restructuring versus Rust/Mojo/Swift where relevant;
- generated allocations, copies, RC operations, indirect calls, and checks;
- compile time and incremental edit time;
- diagnostic locality and repair quality;
- native runtime/size;
- human implementation/review friction;
- agent first-pass compile rate and repair iterations using structured compiler
  feedback.

## 27. Immediate sequencing

The next design/implementation order should be:

1. finish abstract-machine decisions for places, dependency sets, validity,
   relocation, destruction, and result-place initialization;
2. prototype `Ref`/`MutRef`/`Span`/`MutSpan` plus user-defined projection hooks;
3. add capability-neutral generics and associated types to the semantic design;
4. prototype checked coherent protocols without overload/specialization search;
5. revise async around same-task direct calls and explicit spawn;
6. add `@no_trap` and formalize effect-summary composition;
7. define raw pointer provenance + FFI/layout contracts;
8. specify deterministic compile-time/reflection and hermetic build boundaries;
9. build conformance/negative/diagnostic corpora before freezing surface syntax;
10. only then rewrite the normative syntax/specification around the proven
    semantic core.

The language should remain aggressively changeable during these experiments.
The purpose of this baseline is to prevent accidental compatibility pressure
from preserving a mechanism after a cleaner semantic answer is known.
