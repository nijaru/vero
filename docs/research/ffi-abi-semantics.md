# FFI and ABI semantics — foreign calls, layout, callbacks, and ownership

Status: **active vNext design direction**. This document supersedes the provisional FFI section of `syntax-reset.md` where they conflict.

Kero must interoperate extremely well with C, system ABIs, operating-system APIs, accelerators, and generated adapters while preserving the language's ownership, initialization, provenance, and failure guarantees.

## Decision summary

1. Declaring a foreign ABI contract is an unsafe act because the compiler cannot prove the foreign symbol matches the declaration.
2. Foreign callable items are unsafe to call by default; a declaration may be exposed as safe only when its complete preconditions are enforceable by the type/signature and the binding author explicitly promises the foreign implementation satisfies them.
3. ABI strings are explicit; do not silently default public foreign declarations to an implementation-dependent ABI.
4. `extern "C"` is a **no-unwind Kero boundary**. Foreign exceptions/panics/longjmp-like control transfer may not cross a Kero frame.
5. Kero initially does not expose a portable `C-unwind` equivalent. Code that can throw/unwind is contained by a generated/handwritten foreign adapter that converts the result to an explicit status/`Result`.
6. Ordinary Kero layout remains compiler-owned. C/foreign layout is explicit and opt-in.
7. `@c_layout` (working spelling) means target C ABI layout, not packed layout and not stable cross-target wire layout.
8. Packed/unaligned fields never automatically produce normal `Ref`/`MutRef` values. Access is lowered through explicit unaligned load/store semantics or generated accessors.
9. C bitfield layout is not modeled by pretending Kero bitfields have one portable C layout. Binding generators use target/compiler ABI information and expose generated integer/storage accessors or opaque layout.
10. Noncapturing Kero functions may lower to compatible C function pointers. Capturing closures require an explicit `(function pointer, context pointer)` bridge whose owner controls registration lifetime.
11. Foreign callbacks declare threading/reentrancy/lifetime behavior; asynchronous callback registration must return/consume an owned registration guard or equivalent protocol object.
12. Opaque/incomplete foreign types are distinct nominal types usable only through pointers/handles until size/layout is known.
13. C variadics are foreign-only, unsafe, and restricted to ABI-compatible promoted argument types. Kero does not initially add its own variadic native calling convention.
14. Direct native C++ ABI interoperability is deferred. Initial C++ support uses Clang/provider/generated adapters and makes exceptions, ownership, templates, and object lifetime explicit.
15. Kero exports stable binaries through explicit ABI contracts, initially C/system ABIs. The normal Kero calling convention and ordinary type layout remain version-private.
16. FFI adapters are visible in KIR with ownership, initialization, provenance, unwind, and effect obligations.

## Why foreign declarations are unsafe

A source declaration can claim a symbol has any signature. The Kero compiler cannot, by examining Kero source alone, prove that the foreign implementation:

- uses the same calling convention;
- receives/returns the same layout;
- initializes output storage as promised;
- respects pointer bounds/alignment;
- keeps or does not keep pointers as declared;
- obeys thread-safety/reentrancy promises;
- does not unwind across the boundary;
- respects ownership/destruction rules.

Rust's 2024 edition moved to requiring `unsafe extern` blocks because merely writing the declaration creates a safety obligation. Kero should adopt that lesson before compatibility exists.

Conceptual syntax:

```text
unsafe extern "C":
    fn strlen(ptr: RawPtr[Byte]) -> USize
```

Exact block/item syntax remains open, but the **declaration boundary itself is unsafe**.

## 1. Safe versus unsafe foreign functions

The conservative default is unsafe callability.

```text
unsafe extern "C":
    fn foreign_read(ptr: RawPtr[Byte], len: USize) -> I32
```

A binding author may explicitly expose a foreign function as safe only when:

1. every caller-side safety precondition is represented and checked by the Kero signature/types; and
2. the binding author promises that the linked implementation satisfies the ABI and behavior contract.

For example a pure math function over plain floating-point values may be safely callable after the declaration itself has been audited.

Do not treat `extern` as synonymous with unsafe *implementation*. The unsafe obligation is specifically the unverified foreign contract. A safe Kero wrapper around audited foreign code is encouraged.

## 2. ABI names are explicit

Foreign declarations and exports state their ABI:

```text
extern "C"
extern "system"
```

Platform-specific ABI names may exist where real systems interfaces require them.

Do not make source silently assume `C` merely because no ABI was written. Ordinary Kero functions use the compiler-owned Kero ABI; foreign functions visibly opt into another contract.

The toolchain diagnoses unsupported ABI/target combinations.

## 3. No unwind across Kero frames

Kero has no portable exception unwinding model. Therefore its default foreign boundary cannot permit a C++ exception, Rust panic-unwind, Objective-C exception, or similar mechanism to traverse Kero frames.

`extern "C"` means:

- the ABI calling convention is C for the target;
- no foreign unwind may cross the Kero boundary;
- no Kero trap/error unwinds into foreign code;
- a foreign unwinding implementation violates the binding contract.

Adapters for throwing languages catch on the foreign side:

```text
C++/Swift/Rust adapter
    catch exception/panic
    -> status + initialized result storage
    -> Kero Result[T, E]
```

This avoids reproducing the complicated cross-language unwind matrix exposed by Rust's `C` versus `C-unwind` ABIs and prevents exception machinery from becoming part of Kero's abstract machine.

If future workloads prove cross-frame unwinding indispensable, it must be designed as a separate ABI/runtime profile. It is not admitted merely because one backend can technically emit unwind tables.

`setjmp`/`longjmp`-style nonlocal transfer across a live Kero frame with owned values is likewise outside safe Kero semantics because it could bypass deterministic destruction.

## 4. Ordinary layout versus C layout

A normal Kero struct has compiler-owned layout:

```text
struct Point:
    x: F64
    y: F64
```

The compiler may choose padding/layout/niche strategies consistent with Kero semantics.

An explicit foreign-layout declaration requests the target's C ABI representation:

```text
@c_layout
struct CPoint:
    x: F64
    y: F64
```

`@c_layout` means:

- declaration order/layout follows the target C ABI rules;
- field Kero types must themselves have defined C-compatible representations;
- Kero records alignment/size in interface metadata;
- the representation is target-specific where C is target-specific;
- it is **not** automatically a portable network/disk serialization layout.

Zig's distinction between normal structs and `extern struct` is useful prior art: only types that need C ABI constraints should pay those constraints.

## 5. Fixed wire/device layout is separate

C layout, packed layout, wire layout, and MMIO layout are not synonyms.

Protocols/device formats need explicit integer widths, endian behavior, offsets, and possibly bit numbering independent of a host C compiler.

Kero should eventually support declarative fixed-layout facilities or verified generated accessors, but those should not overload `@c_layout`.

For a packet header, it is often better to represent the storage as bytes and provide checked endian-aware projections than to cast arbitrary network bytes directly to a host struct.

## 6. Packed and unaligned fields

A packed field may not satisfy the alignment required by its type.

Therefore this must not silently create an ordinary reference:

```text
ref packed.field      # reject if field is not provably aligned
```

Safe packed access can use compiler-known unaligned load/store operations:

```text
let x = packed.field          # value load with unaligned semantics
packed.field = x              # unaligned store where mutation is allowed
```

or generated named APIs when volatile/device/bit-level behavior differs.

A normal `Ref[T]`/`MutRef[T]` promises the alignment/access properties of an ordinary Kero place. Kero should not weaken every reference because packed C structs exist.

If an unaligned first-class view proves necessary, it must be a distinct capability/type with appropriately restricted operations, not an ordinary `Ref[T]` in disguise.

## 7. C bitfields

C bitfield allocation/order is ABI/compiler/target dependent. Kero should not define a source bitfield layout and claim that it universally matches C.

C binding generators should use the actual target ABI information from Clang/provider tooling and expose one of:

- opaque backing storage plus generated getters/setters;
- generated integer masks/shifts verified for the target;
- a target-specific explicit packed representation where equivalence is proven.

For Kero-native fixed bitfields, define Kero's own deterministic bit numbering/backing-integer rules separately from C interop.

This keeps protocol/device bit layouts reproducible and prevents C implementation details from becoming language semantics.

## 8. Unions

Foreign unions require explicit representation and unsafe read semantics unless an active discriminator is statically tracked by a safe wrapper.

Writing a union field may be allowed as initialization of raw foreign storage. Reading a field whose active representation is not known is unsafe because the bytes may not form a valid value of that Kero type.

Prefer generated tagged safe wrappers when the foreign API supplies a discriminator.

Kero's normal algebraic `enum` remains the safe sum type; a C union is an FFI representation primitive, not a second normal data-model feature.

## 9. Opaque and incomplete foreign types

C/C++ frequently exposes incomplete types:

```c
struct sqlite3;
```

Kero should support an opaque nominal foreign type that has identity but no known size/layout:

```text
extern type Sqlite3
```

Working syntax only.

Properties:

- it cannot be instantiated by value;
- `size_of`/field access are unavailable;
- pointers/handles to it are allowed;
- ownership is established by wrapper APIs such as `Database` rather than inferred from the pointer;
- if a later declaration defines layout, compatibility must be explicit rather than silently changing an imported opaque contract.

Opaque handles should be preferred over integer handles when the foreign ABI uses typed pointers.

## 10. Pointer ownership at FFI boundaries

A raw foreign pointer does not imply ownership.

Bindings/adapters distinguish conceptual contracts such as:

- borrowed pointer valid only for the call;
- borrowed pointer valid until another foreign operation;
- returned borrowed pointer dependent on a handle;
- newly allocated owned pointer requiring a named destroy function;
- foreign-retained pointer/callback context;
- nullable pointer;
- pointer + explicit length;
- pointer to uninitialized output storage.

The low-level `extern` signature may necessarily use raw pointers, but the safe Kero wrapper converts these contracts into `Ref`/`Span`/owned handle/result-place semantics.

Do not make annotations on `RawPtr` magically prove foreign lifetime behavior. The proof boundary is the audited adapter.

## 11. Out parameters and initialization

FFI out parameters integrate with Kero's result-place/initialization model.

Foreign APIs that initialize caller storage receive explicit uninitialized storage/pointers under an unsafe adapter. The adapter proves which success statuses initialize which fields and only then converts storage into a valid `T`.

A failed foreign call may not cause Kero to drop uninitialized output storage as a live `T`.

For multi-output APIs, initialized-field masks/guards may be generated internally. Ordinary safe callers see an owning tuple/struct/`Result` rather than manual uninitialized state.

## 12. Foreign destruction

An owned Kero wrapper around a foreign handle records exactly one destruction authority.

Example conceptual wrapper:

```text
struct FileHandle:
    raw: RawPtr[CFile]

    drop fn(...):
        c_fclose(raw)
```

The raw field is representation data; the wrapper's destructor is responsible for the foreign release.

If a foreign destructor recursively destroys storage that Kero fields would otherwise own, the declaration requires an explicit unsafe foreign-drop contract so Kero does not also recursively destroy the same resources.

No double ownership between Kero and foreign runtimes is permitted by safe wrappers.

## 13. Function pointers and noncapturing callbacks

A noncapturing Kero function with a compatible foreign signature can lower to a C ABI function pointer when explicitly exported/coerced as such.

The function must obey the foreign ABI restrictions:

- no Kero-native aggregate/layout assumptions beyond the ABI;
- no unwinding;
- no dependent Kero references unless represented through compatible raw ABI parameters;
- declared thread/reentrancy behavior as required by the foreign caller.

An ordinary capturing closure cannot fit in a C function pointer because it has an environment.

## 14. Capturing callback bridges

The standard bridge is explicit function + context:

```text
extern "C" fn trampoline(ctx: RawPtr[Void], ...)
context: RawPtr[Void]
```

A high-level adapter owns the closure environment and registration lifetime.

Conceptually:

```text
let registration = foreign_api.register_callback(callback)
...
drop/consume registration
```

`registration` is an owned resource guaranteeing:

- the context remains alive while callbacks may occur;
- unregister/shutdown completes before context destruction;
- thread transfer requirements (`Send`/`Sync`) are checked from the callback contract;
- the callback cannot retain dependent views beyond their proven lifetime;
- foreign callback errors cannot unwind through C.

This directly addresses a common FFI failure mode: the callback remains registered after its language-side environment was destroyed.

## 15. Callback threading and reentrancy

A binding must state whether a callback:

- runs synchronously before the foreign call returns;
- can be invoked reentrantly;
- can be invoked later;
- can run on arbitrary foreign threads;
- can run concurrently;
- participates in signal/interrupt constraints.

These distinctions affect capture legality and synchronization.

Do not infer “same thread” merely because a callback was registered from that thread. Rust's FFI documentation explicitly warns that foreign libraries may invoke registered callbacks from their own threads.

Kero's binding generator/provider metadata should make such contracts machine-readable where available, while handwritten unsafe adapters document obligations otherwise.

## 16. Variadics

C variadic functions are supported only at a foreign ABI boundary where required.

They are unsafe because the callee interprets arguments according to a format/protocol not represented in the C type system.

The compiler:

- applies the target C default argument promotions exactly;
- rejects Kero-only aggregate/reference types without defined variadic ABI representation;
- permits only ABIs for which variadic calling rules are specified;
- does not use C variadics as Kero's own normal variadic-function feature.

Safe wrappers should replace common format-driven calls with typed builders/macros/APIs.

## 17. Foreign statics and TLS

Foreign globals are unsafe declarations by default because Kero cannot prove initialization, validity, synchronization, or mutability contracts.

A read-only foreign static may be safely wrapped only when the adapter proves:

- it is initialized before observation;
- its representation is valid;
- foreign code will not mutate it in violation of Kero access rules.

Mutable foreign globals remain behind explicit unsafe/synchronization wrappers.

Foreign TLS uses target/platform ABI support and has its own initialization/destruction contract; it does not become an ordinary Kero global automatically.

## 18. C++ interoperability

Do not initially promise that Kero natively understands every C++ ABI surface.

C++ interop involves:

- overloaded/name-mangled symbols;
- templates and instantiation;
- member pointers;
- multiple/virtual inheritance;
- exceptions;
- constructors/destructors and placement rules;
- references with C++ alias assumptions;
- ABI differences across Itanium/MSVC/platform versions;
- standard-library ABI/version coupling.

Initial strategy:

1. parse C++ headers using Clang/provider tooling;
2. generate an adapter layer with a stable simple ABI (often C-shaped or an explicitly versioned provider ABI);
3. catch C++ exceptions on the adapter side;
4. expose Kero ownership/destruction wrappers;
5. monomorphize/wrap selected templates explicitly;
6. preserve zero-copy pointers/spans when their lifetime contract can be expressed safely.

Mojo/Clang/C++ provider integration can be first-class without making C++ semantics part of the Kero language definition.

Revisit direct C++ ABI calls only for subsets where the ABI and safety contract are mechanically specified and the benefit is material.

## 19. Exporting Kero

Kero can export functions through explicit foreign ABI declarations/attributes.

Conceptual shape:

```text
@export("kero_process")
extern "C" fn process(input: CSpan, output: RawPtr[CResult]) -> I32:
    ...
```

Export validation ensures:

- every parameter/result has ABI-defined representation;
- no Kero exception/unwind exists;
- dependent Kero values do not escape without an ABI representation/lifetime contract;
- symbol naming/visibility is explicit;
- traps crossing the boundary follow the selected process/platform abort policy rather than unwinding;
- callbacks/handles use explicit ownership protocols.

Public stable libraries should usually expose an opaque handle + versioned C ABI or other explicit stable ABI rather than freezing ordinary Kero object layout.

## 20. ABI evolution

Kero distinguishes:

- source compatibility;
- normal Kero package/compiler-version ABI;
- explicit stable foreign ABI.

A type marked `@c_layout` can still be source/API incompatible if fields change. Stable exported ABI tooling should compare:

- symbol names;
- calling conventions;
- parameter/result widths/layout;
- enum/tag values;
- struct size/alignment/offsets;
- ownership/nullability contracts recorded in Kero metadata;
- unwind/threading/callback contracts.

Do not infer ABI compatibility from source names alone.

## 21. FFI effects

Calling an FFI function may have operational effects not visible in C's type system:

- allocate;
- block;
- invoke callbacks/reentrancy;
- touch thread-local/global state;
- perform I/O;
- trap/abort;
- synchronize.

A Kero safe wrapper/provider declaration supplies a conservative effect contract. Unknown foreign calls cannot be used under `@no_alloc`, `@no_block`, or similar guarantees unless an audited provider contract establishes compatibility.

The compiler must not inspect a foreign symbol's machine code and infer a stronger source contract opportunistically.

## 22. KIR representation

KIR should represent foreign calls with explicit fields for at least:

- ABI/calling convention;
- symbol identity/linkage;
- parameter/result layout;
- initialized/uninitialized storage state;
- raw provenance establishment/transfer;
- ownership handoff/return;
- may-unwind = false for ordinary Kero FFI;
- callback/reentrancy metadata when modeled;
- operational effect summary;
- source unsafe-obligation IDs.

This allows alternate backends and tooling to preserve the same FFI contract rather than reconstructing semantics from source attributes.

## 23. Explicit non-goals for the initial stable FFI

Do not require initial support for:

- cross-language exception unwinding;
- arbitrary C++ templates as Kero generics;
- automatic ownership inference from raw C signatures;
- portable direct C bitfield source declarations;
- transparent conversion from `char*` to UTF-8 `Str`;
- implicit closure-to-function-pointer allocation/trampolines;
- a stable native Kero ABI;
- every historical calling convention on every target.

These may be added when actual platform workloads require them and their contracts are specified.

## Open surface questions

The semantics above are stronger than the syntax. Leave these open until implementation/prototype feedback:

1. `unsafe extern "C":` block versus per-item `unsafe extern "C" fn` syntax;
2. `@c_layout` versus `@repr(C)` naming;
3. exact syntax for opaque foreign types;
4. whether safe-callable audited extern items use a `safe` qualifier or are exposed only through wrappers;
5. stable-export/versioning attribute spelling;
6. whether unaligned first-class references ever earn a public type.

## Acceptance tests

Before freezing FFI, require:

1. libc calls with raw pointers and safe wrappers;
2. C struct/union/enum layout verification against Clang on x86-64/AArch64 and Windows/System V ABIs;
3. packed struct with misaligned 64-bit field where normal reference formation is rejected;
4. target-specific C bitfield binding generated and verified against Clang layout;
5. C opaque handle with deterministic Kero destructor;
6. fallible out-parameter initialization with no drop of uninitialized storage;
7. synchronous callback borrowing caller data;
8. asynchronous callback registration owning a context until unregister/join;
9. foreign-thread callback requiring `Send`/`Sync` contracts;
10. C variadic call with correct promotions and invalid-type diagnostics;
11. C++ throwing API contained by adapter and returned as Kero `Result`;
12. C++ template instantiation through generated adapter;
13. UTF-8/UTF-16/native-string adapters;
14. stable C export compatibility report across library revisions;
15. `@no_alloc` code rejecting an unknown foreign call and accepting an audited allocation-free provider wrapper.
