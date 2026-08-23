# Design decision audit — what is core, provisional, or still under review

Status: active greenfield audit. This file classifies the design work on `design/greenfield-reset`; it is not a syntax freeze.

## Rule

A distinction can be architecturally necessary without deserving a dedicated keyword, protocol, type, or user-visible annotation.

Promote a mechanism into ordinary source only when at least one of these is true:

1. libraries cannot enforce the invariant themselves;
2. hiding the mechanism would hide an important cost or ownership transition;
3. the compiler needs the declaration to check callers independently;
4. repeated workloads show that inference alone is insufficient or ambiguous.

Everything else should prefer compiler facts, library types, or tooling.

## A. Decisions that currently earn a place in the semantic core

These are the strongest conclusions of the audit and should be treated as working commitments unless executable workloads disprove them.

### Ownership and access

- affine ownership for non-`Copy` resource values;
- shared access by default, explicit exclusive `mut`, explicit ownership-taking `owned`;
- ownership transfer is distinct from physical relocation;
- result-place/in-place initialization is semantic, not optional copy elision;
- no user-written lifetime/origin variables in ordinary APIs;
- flow-sensitive place/projection checking with last-use reasoning;
- first-class dependent view values whose dependencies propagate structurally through arbitrary user-defined aggregates;
- no universal safe `forget`/leak operation that can erase a mandatory cleanup obligation;
- deterministic synchronous destruction on every normal safe lifetime end;
- unsafe invariant-bearing representation fields and machine-readable unsafe obligations.

### References and unsafe memory

- references/views are semantic access to places, not necessarily pointer-shaped ABI objects;
- address identity is requested explicitly rather than assumed for every reference;
- raw pointer address and dereference provenance/authority are distinct;
- creation of a raw pointer should not by itself freeze safe source access forever;
- safe values are always initialized and valid for their type;
- byte-readable, byte-constructible, and zero-valid representation promises are distinct facts;
- C/C++ type-based aliasing is not a general Kero optimization contract.

### Generics and abstraction

- definition-checked generics;
- capability-neutral generic parameters;
- associated types;
- global coherent nominal protocol conformance;
- no general overlapping semantic specialization;
- no score-based free-function overload resolution;
- explicit dynamic type erasure/dispatch;
- no class inheritance or pervasive nominal subtype lattice;
- method-level dynamic-dispatch compatibility rather than all-or-nothing protocol object safety.

### Failure, effects, and cleanup

- typed `Result[T, E]` and `Optional[T]` for recoverable failure/absence;
- no portable exception unwinding;
- `?` remains a fixed, high-signal propagation construct rather than a programmable control-flow protocol initially;
- traps are distinct from recoverable errors and make no cleanup guarantee;
- deterministic `defer` plus destruction for synchronous normal cleanup;
- a small symbolic algebra of operational effects for higher-order code rather than a general algebraic-effect/handler runtime.

### Async and concurrency

- `async` means suspension, not task creation;
- `await f()` is a direct same-task call that may suspend;
- concurrency is source-visible through explicit structured spawn;
- no safe detached-task-by-default model;
- cooperative inherited task cancellation rather than a cancellation/context parameter threaded through every async signature;
- `Drop` never suspends; async cleanup is lexical/structured control flow;
- `Send` and `Sync`-like transfer/access capabilities remain separate from ordinary ownership;
- explicit atomics/memory order and a standard happens-before model;
- CPU/data parallelism remains distinct from async I/O concurrency.

### Memory management domains

- ordinary deterministic ownership is the default;
- shared ownership, arenas/regions, tracing, and foreign/device memory are explicit choices rather than implicit global semantics;
- resource finalization remains deterministic even when payload objects live in a tracing domain;
- reference-count optimization/reuse may be aggressive in KIR without making ARC implicit source semantics.

### Toolchain and evolution

- Kero owns a target-independent semantic KIR/abstract-machine contract;
- safe semantics never weaken with optimization profile;
- compile-time execution and generated code run in a hermetic/sandboxed capability model;
- no unrestricted dependency build scripts with ambient host authority;
- ordinary native Kero layout/ABI is not frozen early;
- stable ABI/layout is explicit and opt-in;
- package/configuration identity is part of semantic type/package identity when configuration changes API or representation;
- humans and agents use the same source language; structured compiler APIs are the agent advantage.

## B. Semantic distinctions that earn a place, but whose public mechanism remains provisional

These must exist in the model but should not yet be frozen as keywords/types/attributes.

### Relocation

The language must distinguish ownership transfer from physical relocation. Whether ordinary source sees a `Relocatable` protocol, an automatically inferred negative property, or a more restricted compiler capability is still open.

Do not stabilize the *name* or require programmers to mention it until intrusive structures, async frames, containers, and FFI initialization have been prototyped.

### View type vocabulary

The model needs shared/exclusive scalar and contiguous dependent views. The exact public family is open:

- `Ref[T]` / `MutRef[T]`;
- `Span[T]` / `MutSpan[T]`;
- access-qualified generic forms;
- a smaller set plus projection capabilities.

Avoid proliferating nominal view types merely because each access mode can be named.

### User-defined projections

User-defined zero-cost projection/reborrowing is required. Exact `project` syntax/protocols are not.

Prefer one small direct-projection abstraction whose access mode follows the receiver. Use ordinary methods/callbacks for projections requiring setup/teardown rather than importing a large accessor vocabulary.

### Operational annotations

The compiler must know allocation/trap/block/suspend facts. `@no_alloc` is already strongly justified. `@no_trap` and especially `@no_block` should remain working spellings until real kernel, DSP, async, and realtime workloads show exactly which guarantees deserve source annotations.

### High-level memory domains

Explicit tracing/region/shared domains are a strong strategy. `TraceDomain`, `Arena`, `Region`, `Shared`, and `Weak` are conceptual library/runtime roles, not yet guaranteed final APIs or core-language types.

### Dynamic erasure

Borrowed mutable and owning erasure need distinct cost/ownership semantics. `DynRef`, `DynMut`, and `DynBox` are working names only.

### Async surface

Direct async semantics are a commitment. `spawn let`, task-group syntax, `async defer`, cancellation-shield syntax, and supervisor naming remain syntax/library experiments.

### Byte representation capabilities

The semantic split between byte exposure, reconstruction, and zero validity is strong. Exact public protocol names (`ByteReadable`, `ByteConstructible`, `Zeroable`) and whether some are compiler-only facts remain open.

## C. Decisions changed by this audit

### 1. Pointer-sized integers should not be the default `Int`

The old preview's `Int`/`UInt` are target-width integer types and unannotated integer literals commonly become `Int`. This makes otherwise portable arithmetic change range/overflow behavior between 32-bit and 64-bit targets.

Target direction:

- pointer/size-width integers should use explicit names such as `ISize` and `USize`;
- indexing, lengths, object sizes, and pointer differences use those types where appropriate;
- integer literals remain arbitrary-precision compile-time values until context chooses a type;
- an otherwise unconstrained runtime integer literal defaults to a fixed-width integer, with `I64` the current preferred candidate;
- systems/ABI code continues to use explicit `I8..I128` / `U8..U128` widths.

The exact unconstrained default (`I64` versus `I32`) should be benchmarked on representative CPU/embedded workloads before freezing, but it must not silently mean pointer width.

### 2. Text should not use `Str[i]` for byte indexing

UTF-8 text has no obvious single-element numeric indexing meaning: byte, scalar, and grapheme are different operations. Returning a byte from `text[i]` is constant-time but visually suggests character indexing.

Target direction:

```text
text.bytes()[i]       # explicit raw-byte view
text.byte_at(i)       # optional convenience API
text.runes()          # Unicode scalar iteration
text.graphemes()      # user-perceived grapheme iteration
```

Numeric `Str`/`String` indexing should be rejected. Byte-range slicing may remain explicit only when the API checks UTF-8 boundaries (or returns `Optional`).

### 3. Closure captures should mirror function ownership defaults

The old preview requires an explicit capture list for every non-`Copy` capture, including read-only borrows. That makes ordinary higher-order code noisier than ordinary calls.

Target direction:

- ordinary captured non-`Copy` values are shared-borrowed by default;
- `Copy` captures may be copied when doing so does not create hidden resource semantics;
- mutable/exclusive capture is explicitly declared;
- ownership-taking capture is explicitly declared;
- spawn/escaping boundaries may require stronger explicit capture/transfer diagnostics;
- capture precision is place-based so one field need not unnecessarily capture an entire aggregate.

Working example:

```text
let summarize = fn():
    buffer.len             # implicit shared capture

let edit = fn[mut buffer]():
    buffer.clear()

let worker = fn[owned job]():
    run(job)
```

This keeps ownership-changing captures visible while removing redundant `[borrow x]` noise.

## D. Still requires focused review before a vNext freeze

These are not holes in the direction; they are areas where the final rule can still create ecosystem debt.

1. **Integer defaults and numeric conversion lattice** — settle `I64` vs `I32` default, integer literal inference, index conversions, SIMD/reduction widening, and C/FFI ergonomics.
2. **String/text API** — finalize UTF-8 slicing, Unicode scalar/grapheme iteration, normalization policy, OS/path strings, and interop without hidden allocation.
3. **Projection protocol** — prove user-defined fields/indexing/cursors/smart pointers can reborrow and project without privileged compiler types.
4. **Closure/callback ownership** — prove inferred shared capture + explicit `mut`/`owned` across escaping closures, async callbacks, task groups, and dynamic erasure.
5. **Relocation/destruction interaction** — intrusive containers, partial field moves, destructors consuming fields, foreign destructors, and guaranteed cleanup.
6. **Tracing domain isolation** — cross-domain references, finalization, concurrency, collector barriers, FFI handles, and `@no_alloc`/realtime exclusion.
7. **Protocol evolution** — associated-type additions, method additions, blanket/conditional conformance evolution, semver tooling, and dynamic witness compatibility.
8. **Atomic memory model** — precise data-race UB boundary, compiler reorder rules, dependency/provenance interaction, and litmus validation on x86-64/AArch64.
9. **FFI/ABI** — callbacks, unwind containment, foreign ownership, variadics, C++ adapters, packed/unaligned fields, bitfields, opaque/incomplete types, and stable export evolution.
10. **SIMD/scalable vectors/accelerators** — layout categories, mask semantics, relaxed FP contracts, predication, vector length, address spaces, and placement/scheduling interaction.
11. **Pattern matching and partial destruction** — destructive match ergonomics, guarded arms, view patterns, open enums, and avoiding hidden copies/moves.
12. **Compile-time/reflection surface** — determine the smallest typed reflection API that handles derive/serialization/FFI generation without turning compiler internals into public AST ABI.
13. **Module/package evolution** — cyclic dependencies, visibility, re-exports, duplicate package instances, public dependency identity, and source-compatible configuration changes.
14. **Verification boundary** — contracts/frame conditions/unsafe obligations should remain erasable and optional without bifurcating the language.
15. **Syntax/parser audit** — revisit generic-application versus indexing ambiguity, attributes/labels, optional punctuation, and formatter/error-recovery behavior after semantics settle.

## E. Criteria before promotion from research to normative spec

A proposed feature must pass all of:

- at least two materially different workloads need it;
- a library/tooling-only solution has been considered;
- interaction with ownership, dependent views, generics, async, errors, effects, FFI, and destruction is specified;
- safe and unsafe behavior is defined in the abstract machine;
- the KIR representation is explicit;
- the feature has negative tests and diagnostic/fix-it cases;
- runtime cost and hidden operations are inspectable;
- public API/evolution consequences are documented;
- a simpler competing mechanism has been rejected with evidence.

The current branch should therefore be read as a **semantic research baseline**, not as 7,000+ lines of equally final language features.
