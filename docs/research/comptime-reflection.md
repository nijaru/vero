# Compile-time evaluation and semantic reflection

Status: **active vNext design direction**. This document refines the metaprogramming portions of `toolchain-metaprogramming-security.md` and `vnext-design-baseline.md`.

Kero needs enough compile-time capability for generic constants, layout-dependent systems code, serialization/schema tooling, derives, bindings, and hardware specialization without turning the compiler AST/type checker into a programmable public ABI.

## Decision summary

1. Kero has deterministic compile-time evaluation using a versioned subset/interpreter of ordinary typed Kero semantics.
2. Compile-time-only functions are ordinary definition-checked functions with an execution-stage restriction, not a second template language.
3. Compile-time execution has no ambient filesystem, network, process, environment, clock, randomness, or host-library authority.
4. Resource use is bounded and diagnosed; compiler evaluation cannot become an unbounded hidden build-script runtime.
5. Reflection initially produces **opaque compile-time semantic handles/descriptors**, not compiler AST nodes.
6. Reflection values do not persist to runtime unless a program explicitly materializes ordinary metadata into a runtime registry/value.
7. Reflection observes Kero semantic declarations/types through normal visibility/privacy rules. It does not bypass private fields merely because code runs at compile time.
8. External reflection of a nominal type exposes only semantic information visible to the reflection call site unless the defining package deliberately publishes additional reflection metadata.
9. Reflection does not initially synthesize/inject arbitrary declarations, AST, or new types and cannot splice arbitrary syntax back into the program.
10. Reflection does not bypass checked generic/protocol requirements or create a SFINAE/duck-typing side channel.
11. Layout queries are explicit target/layout operations distinct from ordinary semantic reflection and do not turn normal compiler-owned layout into stable public ABI.
12. Compiler-verified derives are a separate high-level facility layered on semantic type structure; ordinary users should not need procedural syntax macros for common `Eq`/`Hash`/format/schema patterns.
13. Arbitrary syntax-generation macros/plugins remain deferred until const evaluation + reflection + derive + build generators prove insufficient on real workloads.
14. If procedural plugins are eventually admitted, they run in the sandboxed capability-declared build environment and consume/produce a versioned syntax/semantic API—not in-process compiler internals.
15. Compile-time reflection/metadata behavior that depends on public structural shape is an explicit API-evolution dependency and compatibility tooling can report it.
16. Exact surface syntax (`comptime`, `const fn`, `meta.of`, annotations) remains open until prototypes establish the smallest useful model.

## Why this boundary

Metaprogramming systems tend to expand until they become a second compiler architecture.

Zig demonstrates the ergonomic power of normal-language compile-time execution and `@typeInfo`, but its broad comptime model deeply shapes name resolution, generics, code generation, and build-time execution.

C++26 reflection now has an opaque reflection value (`std::meta::info`) plus reflection operators and splice facilities capable of generating code/type structure. This is powerful, but C++ must support a very broad existing template/metaprogramming ecosystem.

Rust's accepted 2026 reflection/comptime project deliberately starts narrower: compile-time-only functions can obtain reflection data as compile-time values, privacy must be upheld, and the MVP explicitly does **not** put reflected types back into the type system. That incremental boundary is a useful lesson for greenfield Kero.

Kero should first solve the majority of structural metaprogramming without committing to arbitrary syntax/type injection.

## 1. Compile-time values

Kero already needs compile-time evaluation for:

- constants;
- array/vector dimensions;
- generic value parameters;
- target feature queries;
- layout assertions;
- static tables;
- protocol/derive metadata;
- hardware scheduling parameters.

Compile-time values use ordinary Kero value semantics where meaningful, but exist in the compiler evaluator rather than requiring a runtime representation.

The evaluator can support compiler-owned arbitrary-precision integer constants and bounded temporary allocation even when the generated runtime code is `@no_alloc`; compile-time evaluator memory is a build resource, not runtime heap allocation.

## 2. Compile-time-only functions

Some functions should be legal only during compilation because their inputs/results have no runtime representation or because they access compiler semantic metadata.

Conceptually:

```text
comptime fn schema[T]() -> Schema:
    ...
```

or:

```text
@compile_time_only
fn schema[T]() -> Schema:
    ...
```

Exact spelling remains open.

Properties:

- body is definition-checked like ordinary Kero;
- calls only operations available in the compile-time capability set;
- result must be consumed during compilation or converted into an ordinary static/runtime value explicitly;
- cannot accidentally be called at runtime;
- diagnostics include compile-time stack/source context.

Do not create an untyped token-template evaluator for this purpose.

## 3. Deterministic execution environment

Compile-time functions receive no ambient authority.

Unavailable by default:

- filesystem reads/writes;
- environment variables;
- network;
- subprocess execution;
- wall clock;
- nondeterministic randomness;
- current working directory;
- undeclared host CPU properties;
- arbitrary dynamically loaded libraries.

Declared build inputs/tools belong to the build graph described in `toolchain-metaprogramming-security.md`, not to ordinary comptime evaluation.

A compile-time function's output is therefore cacheable from semantic inputs/toolchain version/resource-policy version.

## 4. Resource limits

Compile-time execution must have explicit limits for:

- total evaluation steps/fuel;
- recursion depth;
- temporary memory;
- generated static data size;
- diagnostic output;
- expansion/derive work.

Limits can be raised by an explicit build policy for legitimate heavy generation, but dependencies cannot silently consume unbounded compiler resources.

A limit failure is a build diagnostic, not runtime program behavior.

## 5. Reflection handle

Use one opaque conceptual reflection handle, working name:

```text
Meta
```

rather than freezing a large family such as `TypeMeta`, `FieldMeta`, `FunctionMeta`, `EnumCaseMeta`, etc. into the core type system prematurely.

C++26's choice of one opaque reflection value has a useful evolution property: the language can add reflected entity kinds without making a public nominal class hierarchy obsolete.

Queries identify/inspect the handle through ordinary typed result enums/records.

Example conceptually:

```text
let m = meta.of[T]()
match meta.kind(m):
    Struct(fields): ...
    Enum(cases): ...
    Scalar(kind): ...
    Opaque: ...
```

Exact API and whether the handle is one built-in type or compiler-known stdlib value remains open.

## 6. Reflection is semantic, not AST

Reflection should expose facts such as:

- nominal identity;
- public/visible kind (struct/enum/scalar/protocol/etc.);
- visible fields/cases and their semantic types;
- generic arguments/parameters where visible;
- protocol conformances required/declared as part of public semantics;
- annotations intentionally exposed for reflection;
- ownership/copy/relocation/dependency capabilities where public/queryable;
- enum case names/tags in semantic order;
- callable signatures/effect guarantees where public.

It should **not** expose compiler-private objects such as:

- parser node IDs;
- HIR/AST class layout;
- inference variables;
- borrow-checker internal graph nodes;
- LLVM/MLIR implementation types;
- source-token trivia unless using a separate syntax-plugin API;
- private declaration details invisible at the call site.

Compiler refactoring must not become source-breaking because a plugin matched an internal AST enum.

## 7. Privacy is preserved

Compile-time evaluation does not grant authority to inspect private fields of arbitrary dependencies.

If package A defines:

```text
pub struct Token:
    private_payload: Secret
    pub kind: Kind
```

reflection from package B may learn that `Token` is a public nominal type and inspect `kind`/other public semantic information, but it cannot enumerate/project `private_payload` merely because a generic serializer requests reflection.

Within the defining module/package, normal visibility rules may expose that field to reflection exactly as ordinary source can access it.

A type/package can deliberately publish schema/serialization metadata through an explicit derive/reflection-export contract when downstream structural access is desired.

This preserves abstraction and semver boundaries.

## 8. Reflection access context

Reflection queries are evaluated in a lexical/package access context, just like ordinary name/member access.

Do not accept a caller-supplied forged `AccessContext` token that can bypass privacy.

If a generic compile-time helper from package B is called inside package A, the design must specify whether private access follows the helper definition context or the invocation context. Leading rule:

> private semantic access follows the **source declaration that performs the reflection query**, not an arbitrary caller's authority.

This prevents an external library from smuggling a generic reflection helper into a private context to exfiltrate fields.

The defining package can instead call its own local derive/schema helper and pass deliberately public metadata outward.

## 9. No type injection/reification initially

Initial reflection can represent/query a type but cannot convert arbitrary runtime/compile-time data into a new compiler type declaration.

Do not initially provide:

```text
meta.make_struct(fields)
splice_type(meta)
inject declaration ...
```

This avoids:

- compiler phase cycles between type checking and generated type creation;
- arbitrary name injection;
- new coherence/orphan interactions during checking;
- source-location/debugging complexity;
- incremental-compilation invalidation explosions;
- a public compiler type-creation ABI.

C++26 proves such mechanisms can be useful; it does not prove Kero needs them in v1.

Revisit only after structural reflection/derive workloads demonstrate an irreducible need.

## 10. Reflection does not become duck-typed generics

A checked generic body cannot evade its declared requirements by reflecting on `T` and attempting arbitrary operations only if they happen to exist.

Disallow/limit reflective queries whose sole purpose is “does method named X happen to compile?”

Generic operations still require declared protocols/capabilities.

Reflection can inspect explicit semantic shape in APIs that intentionally opt into structural behavior (serialization/debug/schema tooling), but it does not recreate C++ SFINAE/Zig comptime duck typing as Kero's normal abstraction model.

## 11. Conformance introspection

Whether `Meta` can query protocol conformance needs care because adding a new conformance could silently change behavior of previously compiled generic code.

Safe initial rule:

- code may inspect conformances explicitly present in the semantic metadata it is authorized to observe;
- using reflection to choose an alternative semantic implementation based on an undeclared optional conformance is discouraged/restricted in public definition-checked generics;
- generic algorithms that depend on `T: P` state `P` normally;
- reflection tooling/schema generation may record conformance facts without turning them into overload/specialization selection.

A future explicit specialization facility, if any, should own the evolution rules rather than hiding specialization inside reflection.

## 12. Layout reflection is separate

Semantic reflection does not imply stable physical layout.

Target-aware compile-time operations can explicitly query:

```text
size_of[T]()
align_of[T]()
```

and, for layouts whose contract permits it, offsets/representation facts.

For normal compiler-owned Kero layout, these values are valid for the current package/toolchain/target build but are **not** a stable external ABI promise.

Private layout changes can alter such compile-time results after recompilation. Compatibility tools can flag public APIs whose documented behavior/layout guarantee depends on those values.

C/explicit stable layouts expose the stronger declared representation contract from `ffi-abi-semantics.md`.

## 13. Field projection through reflection

Structural code generation eventually needs to operate on reflected fields without losing static type safety.

Do not solve this by returning an untyped `Any` runtime value.

Prototype two constrained approaches:

1. compile-time iteration that specializes a body for each visible field descriptor/type; or
2. compiler-verified derives that generate ordinary typed field operations from semantic descriptors.

The generated result is ordinary typed Kero/KIR and must pass ownership/dependency/effect checking.

Do not expose a runtime reflection field accessor as the only mechanism; that would force dynamic dispatch/type erasure into otherwise static serializers.

## 14. Derive layer

Common structural protocol implementations deserve a first-class derive mechanism before procedural macros.

Initial candidates:

- `Copy`/representation-safe compiler capabilities where valid;
- `Eq`/`Hash`;
- debug/display structure where privacy policy permits;
- serialization/schema hooks only with explicit format/library annotations;
- FFI/layout checks for generated bindings.

A derive:

- is requested explicitly on the nominal declaration or build/schema configuration;
- uses compiler/stdlib-versioned semantic recipes;
- generates normal typed operations visible in compiler metadata/source maps;
- cannot bypass private invariants or unsafe-field obligations;
- fails with a diagnostic pointing at the field that prevents derivation.

External extensible derives can be considered later through sandboxed plugins.

## 15. Reflection annotations

Libraries may need metadata such as serialization rename/skip/range/unit information.

Prefer **typed/versioned annotations** associated with a library/schema rather than arbitrary compiler-recognized strings.

Annotations visible to external reflection must be explicitly public/reflection-visible; private implementation annotations do not automatically leak.

Exact annotation syntax is deferred to the syntax/reflection prototype.

Do not turn every attribute into globally reflected stable API metadata by default.

## 16. Static data generation

Compile-time code may produce ordinary immutable values/tables embedded into the output when their runtime type has a valid static representation.

Examples:

- lookup tables;
- parser tables;
- Unicode/protocol metadata;
- generated perfect hashes;
- hardware schedules.

The build artifact records generated-data size and source/comptime origin.

Large static generation is subject to build policy/resource limits and should not silently add megabytes of binary data without tooling visibility.

## 17. Target queries

Compile-time code may inspect declared target/profile facts provided by the hermetic build graph:

- architecture;
- pointer width;
- endianness;
- supported ISA features selected by the target contract;
- address spaces/profile capabilities;
- freestanding/hosted runtime capabilities.

These are explicit build inputs and therefore deterministic.

It cannot query the **host** machine opportunistically and assume the build target matches it.

## 18. Errors and diagnostics in comptime

Compile-time functions use normal typed `Result`/Optional for expected computation failure.

A compile-time assertion/diagnostic primitive can fail compilation with structured source-attached information where the condition represents an invalid program/configuration rather than ordinary value absence.

Do not use exception unwinding inside the evaluator as Kero source semantics.

Tooling receives a stack of compile-time calls/source locations and structured notes/fix suggestions where provided.

## 19. KIR/evaluator relationship

Compile-time execution should share as much semantic machinery as practical with typed KIR/reference semantics:

- arithmetic/trap behavior;
- pattern matching;
- generics/protocol calls allowed at compile time;
- initialization/ownership for evaluator values;
- deterministic control flow.

But compiler-only `Meta` handles and target descriptors are evaluator intrinsics with no ordinary runtime lowering.

This avoids a second subtly different language implementation.

## 20. Runtime reflection is explicit

Kero does not automatically emit a global runtime type metadata registry.

If an application wants runtime introspection (game editor, serialization, plugin system), a compile-time tool/library can materialize an explicit runtime schema/witness table for selected types.

That cost appears in binary size/data and can be stripped when unused.

Dynamic protocol erasure carries only the witness/type identity required by that abstraction, not all compiler reflection metadata.

## 21. No arbitrary AST macros initially

Do not stabilize token/AST quote/splice procedural macros before the reflection/derive prototypes.

Reasons:

- macros become an alternate syntax/name-resolution system;
- source tools must expand them to understand generated declarations;
- compiler AST/schema becomes ecosystem API;
- arbitrary generators can hide imports/unsafe/allocations/build behavior;
- diagnostics/source maps become harder;
- proc macro ecosystems tend to accumulate syntax features the language can no longer improve directly.

Declarative repetition/templates may still be justified for syntax-only boilerplate later, but must have hygienic, typed/scoped semantics and a clear problem that reflection/normal generics cannot solve.

## 22. If procedural plugins become necessary

They run out-of-process/sandboxed with declared capabilities.

Required properties:

- versioned stable syntax/semantic input format;
- hygienic generated identifiers;
- explicit declared generated output modules/items;
- no ambient network/filesystem/process access;
- deterministic resource limits/cache key;
- structured diagnostics/source maps;
- generated code subjected to normal parsing/type/ownership/unsafe rules;
- package manifests expose plugin dependency and permissions.

Do not load arbitrary dependency-native shared libraries directly into the compiler process.

## 23. Semver/evolution

Reflection can make previously private implementation details behaviorally observable if designed carelessly.

Rules:

- external semantic reflection obeys visibility;
- field/order/schema behavior over public structural fields is an intentional dependency;
- private fields are not exposed merely for generic convenience;
- normal layout details are not stable ABI promises;
- Unicode/compiler/metadata versions are build inputs;
- generated public declarations from derives/plugins are included in API fingerprints.

Compatibility tooling can report when a public type's reflected schema changes under an explicit reflection/schema contract.

## Open surface questions

Leave unresolved until prototype workloads:

1. compile-time-only function spelling (`comptime fn`, attribute, `const fn` distinction);
2. exact `Meta` production/query API;
3. whether one opaque built-in handle or an opaque stdlib capability is best;
4. field-specialization iteration syntax;
5. derive request/typed annotation syntax;
6. exact target-query API;
7. whether a small hygienic declarative macro system is needed before procedural plugins;
8. whether any restricted type splicing/reification earns a later feature.

## Acceptance workloads

Before expanding the model, implement/prototype:

1. enum-to-string without hand-written repetition;
2. structural debug formatting respecting privacy;
3. JSON/binary schema generation for public/opt-in fields;
4. high-performance generated serializer with no runtime reflection allocation;
5. CLI/options parser derived from typed annotations;
6. FFI binding metadata/layout assertions;
7. register/packet descriptor table generation;
8. target-specific SIMD kernel configuration;
9. perfect-hash/static lookup table generation;
10. external generic reflection attempt against private fields correctly rejected;
11. runtime reflection registry materialized explicitly and binary-size measured;
12. compiler cache/reproducibility test proving no host ambient authority;
13. adversarial comptime infinite loop/memory explosion stopped by resource limits;
14. comparison against Zig comptime, Rust reflection MVP, C++26 reflection, and macro/derive equivalents on source complexity, compile time, diagnostics, and generated-code visibility.

Only if these workloads expose an irreducible need should Kero add arbitrary syntax/type injection.
