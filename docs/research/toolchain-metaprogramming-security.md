# Toolchain, metaprogramming, and build security

Status: **active vNext design direction**.

A programming language's safety story ends at the compiler process if merely
building a dependency can execute arbitrary host code. Kero should treat package
acquisition, compile-time execution, generated code, and build actions as part of
the language security and reproducibility model from the beginning.

This is not hypothetical. On August 20, 2026, compromised Rust crates pulled a
typosquatted dependency whose `build.rs` downloaded and executed a malicious
payload during compilation. No application code needed to invoke the crate.

Reference:
- <https://blog.rust-lang.org/2026/08/20/supply-chain-attack-on-arrayref/>

## Decision summary

Kero should adopt these defaults:

1. dependency acquisition and compilation are separate phases;
2. package versions resolve to immutable content hashes;
3. normal compilation executes **no arbitrary native dependency code**;
4. const/comptime evaluation runs in a deterministic versioned interpreter/KIR
   environment;
5. macros, if admitted, run sandboxed with declared capabilities and structured
   inputs/outputs;
6. no ambient filesystem, network, process, environment, clock, randomness, or
   secrets during ordinary compile-time execution;
7. generated syntax uses hygienic/versioned semantic APIs, not compiler-private
   mutable AST internals;
8. build tools/actions are explicit graph nodes with declared executable,
   inputs, outputs, environment, and permissions;
9. network access is prohibited during the build phase by default;
10. conditional package configuration is part of package identity rather than
    silently unioned transitively;
11. the toolchain emits a machine-readable provenance/SBOM/build-attestation
    record;
12. macro/build permissions are locked and reviewable like dependency versions;
13. IDE/type-check operation cannot unexpectedly gain more execution authority
    than normal compilation;
14. generated code is inspectable, source-mapped, deterministic, and bounded;
15. metaprogramming is layered from least powerful to most powerful instead of
    beginning with arbitrary procedural AST mutation.

## 1. Separate acquisition from build

A Kero build should not spontaneously contact the internet.

Conceptual workflow:

```text
kero resolve / kero fetch
    ↓
content-addressed dependency store
    ↓
kero build --locked
```

The acquisition phase may use configured registries, VCS, mirrors, corporate
proxies, or offline caches. It resolves exact content identities.

The build phase consumes only the resolved local content graph unless the user
explicitly grants an exceptional build action network authority.

This makes “the compiler needs internet access” a configuration smell rather
than an ecosystem norm.

## 2. Immutable package content

The lockfile records more than semantic versions:

- canonical package identity;
- exact source/content hash;
- selected package configuration;
- dependency graph;
- target/provider constraints where identity-affecting;
- macro/build-action permissions;
- relevant external-tool hashes/identities;
- language/toolchain compatibility range.

A normal locked build rejects content that does not match.

Go's module system is useful prior art: module contents are cryptographically
hashed, `go.sum` verifies fetched content, and the checksum database provides a
public append-only consistency mechanism so a version cannot silently mean
different source to different users.

References:
- <https://go.dev/ref/mod>
- <https://go.dev/blog/supply-chain>

Kero need not copy Go's exact global infrastructure, but should preserve the
properties:

- immutable version content;
- explicit dependency updates;
- independently auditable content identities;
- mirrors/proxies cannot silently substitute source.

## 3. No unrestricted `build.rs` equivalent

Do not make “dependency contains a program which Cargo/compiler automatically
runs on my workstation” an ordinary package capability.

Rust's August 2026 `arrayref` incident is especially instructive because the
malware lived entirely in build-time execution. The application did not need to
link or call malicious logic.

If a Kero package needs code generation or a foreign build, it declares a
**build action** in the manifest/build graph.

A build action states:

```text
executable/tool identity
input files/resources
output paths
arguments
selected environment values
filesystem read roots
filesystem write roots
network permission (normally none)
process/subprocess permission
resource/time limits
```

The root project/policy can deny, inspect, or separately approve such actions.
Transitive dependencies do not silently acquire host authority.

## 4. Deterministic const evaluation

Const expressions and compile-time functions should execute in a
Kero-controlled versioned interpreter/KIR subset.

By default they have:

- deterministic arithmetic and language semantics;
- no filesystem;
- no network;
- no process execution;
- no host environment variables;
- no wall-clock time;
- no nondeterministic RNG;
- bounded CPU/instruction budget;
- bounded memory;
- bounded recursion/stack;
- deterministic diagnostics.

The same inputs therefore produce the same result under the same language/toolchain
version.

Compile-time resource exhaustion is a compilation diagnostic, not permission to
hang an IDE indefinitely.

## 5. Layer metaprogramming capability

Kero should not jump immediately to arbitrary procedural macros.

Recommended order:

### Layer 1 — const values and const generics

Arithmetic, tables, dimensions, target-independent constants, bounded pure
computation.

### Layer 2 — typed compile-time functions

Normal Kero functions over compile-time values under the restricted environment.
No syntax mutation required.

### Layer 3 — compiler-verified derives/synthesis

High-value structural operations such as:

- `Eq`/`Hash`/`Clone`/`Copy` where safe;
- trace descriptors;
- serialization schema descriptors;
- FFI/layout metadata;
- diagnostics and reflection metadata.

These use semantic type descriptors and produce a known declaration role.

### Layer 4 — structural semantic reflection

Read-only stable descriptors for:

- fields/cases;
- types and generic arguments;
- protocol conformances;
- attributes explicitly exposed to reflection;
- layout facts only when source contract permits them.

Reflection obeys module privacy. A macro in another package cannot inspect
private representation merely because it executes at compile time.

### Layer 5 — hygienic syntax/declaration generation

Only if real workloads survive the earlier layers poorly.

A generated declaration is tied to an explicit macro role and invocation site;
the macro cannot arbitrarily rewrite unrelated syntax or mutate compiler state.

## 6. Macro sandbox

If procedural/semantic macros are admitted, they execute in a sandboxed runtime
(Wasm-like or Kero interpreter) rather than as arbitrary in-process native
compiler plugins.

Swift's macro design is useful prior art: macro implementations are sandboxed
without ambient filesystem/network access, and additional information is meant
to flow through the expansion context so the compiler can track dependencies.

Reference:
- <https://forums.swift.org/t/pitch-2-package-manager-support-for-custom-macros/63868>

Kero should go further by making the sandbox part of the normative toolchain
contract rather than a package-manager implementation detail.

## 7. Declared external resources

Some metaprograms legitimately need files — embedded schemas, protocol
descriptions, shaders, generated bindings, assets.

Do not solve this by granting arbitrary filesystem access.

The manifest/invocation declares the resource as an input:

```text
resource "schema/api.json"
```

The compiler/build system passes its content/handle through a tracked API. The
resource hash becomes part of the cache/build key.

This is better than a macro calling `open("../../whatever")` because:

- the dependency is visible;
- caches invalidate correctly;
- sandbox policy is simple;
- remote builds know what to transfer;
- agents/tools can see the full build graph.

Swift's macro discussion independently recommends loading file contents through
the expansion context rather than direct filesystem access for the same cache/
dependency reason.

## 8. Hygiene and name lookup

Generated syntax must be hygienic by default.

A macro should not accidentally capture or shadow a caller's lexical binding
merely because both use the identifier `tmp`.

When a macro intentionally introduces a caller-visible declaration, that role is
explicit in its macro interface.

Name resolution for generated code follows the semantic context declared by the
macro API, not textual concatenation.

Do not copy the C preprocessor model.

## 9. Stable semantic API, not compiler AST plugins

Compiler internal AST/KIR nodes will evolve. Third-party metaprogramming must
not make those internal structures a permanent compatibility surface.

Expose a versioned semantic syntax/type API containing only supported concepts.
The toolchain can translate it to whatever internal representation exists.

Benefits:

- compiler refactoring freedom;
- deterministic serialization/caching;
- sandbox boundary;
- compatibility/version negotiation;
- agents and language servers can consume the same semantic model.

A plugin should never receive a mutable pointer into rustc/Clang-like compiler
internals.

## 10. Expansion is inspectable

Every generated declaration/expression has:

- invocation/source origin chain;
- generator package/version/hash;
- generated semantic form;
- diagnostics attached to source/expansion spans;
- an `expand`/inspection command;
- stable formatting.

The compiler can present both “error in generated code” and “macro input that
caused it” without dumping an unreadable synthetic file.

For agents, generated APIs should be queryable through the same semantic server
rather than requiring text scraping.

## 11. Bound expansion complexity

Macro systems can create pathological compile times and gigantic generated
programs.

Kero should impose configurable deterministic limits on:

- expansion depth;
- generated node count/bytes;
- interpreter steps;
- memory;
- emitted diagnostics;
- recursive macro invocation.

Trusted root projects may raise limits. A transitive dependency cannot
unilaterally consume arbitrary workstation resources.

## 12. Package configuration is identity, not global feature union

Cargo-style feature unification is convenient but can make the meaning of one
package instance depend on unrelated transitive users of the same dependency.
That weakens local reasoning and makes API/security analysis harder.

Kero should prefer:

```text
PackageInstance = package + version/content + target + declared configuration
```

A configuration parameter is typed/declared by the package. If two dependents
require incompatible semantic configurations, the build graph either:

- creates two package instances when type/API identity boundaries permit it; or
- diagnoses a conflict.

Only configuration explicitly declared **additive and safely unifiable** may be
unioned.

This prevents a distant dependency from silently turning on networking, TLS,
logging, allocator behavior, unsafe acceleration, or another semantic feature in
a package used elsewhere.

## 13. Public dependency identity

If public API types expose a dependency's nominal types, the exact package
identity/configuration participates in API identity.

Two builds cannot accidentally treat:

```text
foo@1/config=A::Type
foo@1/config=B::Type
```

as the same nominal type if those configurations can change representation or
semantics.

The compiler emits this identity in API metadata and gives human-readable
conflict diagnostics rather than linker-time mystery errors.

## 14. External native tools

Some ecosystems require `protoc`, bindgen, shader compilers, assemblers, CMake,
etc.

Kero can support them, but as explicit **tool actions** rather than hidden shell
commands inside source packages.

A tool action declares:

- tool name and content/version identity;
- arguments as an array, not an ambient shell command string;
- declared inputs/outputs;
- target/platform requirements;
- permissions;
- whether outputs are deterministic/cacheable.

The build system can then sandbox, remote-execute, cache, log, or prohibit the
action.

A package manager should never need to interpret arbitrary shell scripts as its
normal extension API.

## 15. Build environment and secrets

Environment variables do not silently affect compilation.

A build action can request named variables/capabilities. The root policy decides
whether they are available.

Secrets are never included in generated outputs/cache keys/logs by default and
should be unavailable to dependency build actions unless the root explicitly
passes a scoped secret capability.

This matters for CI and agent-run builds: compromised packages should not be able
to enumerate cloud credentials, SSH keys, tokens, or the developer home directory
merely because a test/type-check operation ran.

## 16. IDE and agent safety

`kero check`, LSP indexing, formatter operation, semantic completion, and
background dependency analysis use the same or **less** execution authority as
normal compilation.

Opening a repository in an editor must not silently execute transitive native
build scripts.

When generated APIs are required for analysis, the IDE can run the corresponding
sandboxed deterministic macro/build step under cached policy. If an action needs
additional authority, the IDE reports that fact rather than auto-granting it.

## 17. Provenance and SBOM output

Every build can emit a machine-readable build provenance record containing:

- Kero compiler/toolchain version/hash;
- target/profile/providers;
- full package graph and content hashes;
- configuration per package instance;
- macro packages and expansion-role versions;
- build tools/actions and their identities;
- declared permissions actually used;
- generated-resource hashes;
- foreign static/shared libraries;
- source revision metadata when available.

This provides the raw data for SBOMs, reproducible-build attestation, incident
response, and agent auditing.

A tool should be able to answer:

```text
Why is this native library in my binary?
Which dependency executed a build action?
Which packages requested network/filesystem/process capability?
What generated this symbol?
Did this build use any unlocked content?
```

without reconstructing the answer from CI logs.

## 18. Registry security

The package ecosystem should distinguish:

- package naming/ownership metadata;
- immutable content identity;
- author/release authentication;
- vulnerability/advisory status;
- yanking/deprecation;
- build capability requests.

A compromised maintainer can still publish malicious **new** code, so hashes do
not solve all supply-chain risk. They do guarantee that reviewers and consumers
refer to the same bits and that a locked build does not silently change.

Useful future infrastructure:

- transparent release log / checksum database;
- signed publisher identities or provenance attestations;
- reproducible-source verification;
- organization policy allowlists;
- dependency capability review;
- registry malware scanning.

But the language/toolchain's strongest defense is simpler: dependency source
code does not automatically get workstation execution authority during a build.

## 19. FFI binding generation

FFI generators are a canonical use case for build-time tooling.

Prefer a sandboxed generator that consumes declared headers/schema/compiler
metadata and emits a typed Kero module + ABI manifest.

If Clang/libclang or another native frontend is required, invoke it as an
explicit external tool action with declared includes/target flags rather than
allowing the generator to recursively inspect the host filesystem.

Generated bindings preserve:

- ABI widths/layout;
- ownership annotations;
- no-unwind contract;
- pointer provenance/external storage requirements;
- unsafe operation IDs;
- source header origin.

## 20. What Kero deliberately rejects

Do not make these normal ecosystem mechanisms:

- C preprocessor-style textual macro substitution;
- unrestricted native compiler plugins;
- automatic transitive shell/build-script execution;
- compile-time network access;
- ambient filesystem reflection;
- environment-sensitive const evaluation;
- arbitrary AST mutation;
- hidden code generation whose output cannot be inspected;
- package features whose semantic union depends on unrelated graph paths;
- editor indexing with more host authority than CLI build.

## 21. Acceptance tests

Before package/macros are stable, require:

1. completely offline locked build after explicit fetch;
2. source/content tampering rejection;
3. sandboxed compile-time function attempting filesystem/network/process access;
4. declared-resource macro invalidating cache only when input changes;
5. deterministic expansion across machines;
6. hygienic nested macros;
7. macro resource/time-limit diagnostic;
8. transitive dependency requesting a forbidden build permission;
9. two differently configured instances of one package without type confusion;
10. intentionally unifiable additive configuration;
11. explicit foreign-tool action with declared headers/output;
12. IDE opening project without arbitrary native dependency execution;
13. provenance/SBOM explanation of every generated artifact;
14. malicious `build.rs`-style fixture proving there is no automatic execution
    path;
15. remote/cache build producing byte-identical semantic artifacts where backend
    determinism permits it.

## Current recommendation

Kero should treat **hermeticity as a language-platform feature**, not an optional
enterprise build-system add-on.

The ideal default is:

> Source dependencies provide source. Compile-time logic runs in a deterministic
> sandbox. Host authority is granted only to explicit, reviewable build actions.

That substantially improves reproducibility, supply-chain safety, editor safety,
and agent autonomy at the same time.