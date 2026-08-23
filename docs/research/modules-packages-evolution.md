# Modules, packages, dependency identity, and evolution

Status: **active vNext design direction**. This document refines `docs/ecosystem/modules.md`; where they conflict, this document is newer research direction.

Kero's module/package system should optimize for deterministic name resolution, fast/incremental compilation, hermetic builds, coherent type identity, and library evolution. It should not inherit Python-style ambient module search, C/C++ textual inclusion, or package-initialization order traps.

## Decision summary

1. Keep **directory = module**: all `.kero` files in one module directory form one logical namespace and declaration unit.
2. Source file order has no semantic meaning.
3. Modules contain declarations, compile-time constants/statics, and tests; there are **no executable top-level/module initializer statements or `init` hooks**.
4. Runtime-bearing global initialization is explicit through a function/owned `Lazy`/runtime object rather than hidden package-load execution.
5. Module import dependencies form a DAG; direct or indirect module import cycles are rejected.
6. Package dependency cycles are rejected by the resolver.
7. Import resolution uses explicit roots; there is no search/fallback order between stdlib, current package, dependencies, filesystem, or environment.
8. Standard-library modules are explicitly rooted under `std.*` rather than receiving privileged bare names.
9. Current-package imports use one explicit root (working concepts `package.*`, `root.*`, etc.); exact spelling remains open.
10. External imports use manifest-declared dependency aliases as their root namespace. Registry/global package names do not participate directly in source lookup.
11. Wildcard/dot imports are rejected. Symbol imports/re-exports name the imported items explicitly.
12. Visibility has at least three semantic levels: module-private, package-private, and public. Exact package-private spelling remains open.
13. Re-export is explicit and becomes part of the exporting module/package public API.
14. Dependencies are private by default. If dependency-defined types/protocols appear in a package's public API or are intentionally re-exported, that dependency is a **public dependency** and becomes part of compatibility metadata.
15. Multiple versions/configurations of the same upstream package may coexist as distinct package instances; their nominal types are distinct unless package identity proves they are the same instance.
16. Package configuration that changes public API/representation/semantics is part of package-instance identity. Do not silently feature-union unrelated transitive requests.
17. Lockfiles select immutable dependency content/configuration identities. Compilation uses the resolved graph without ambient network access.
18. Normal Kero package ABI remains rebuildable/version-locked; public source/API identity and explicit stable foreign ABI are separate contracts.
19. Imports do not cause runtime side effects merely by loading a module.
20. Module/type/protocol extension coherence is independent of import order; importing another module cannot change which conformance implementation wins.

## 1. Directory = module remains strong

Example layout:

```text
src/
  parser/
    lexer.kero
    parser.kero
    errors.kero
  db/
    page.kero
    cache.kero
```

Each directory is one logical module.

Benefits:

- large modules can be split without `mod.rs`/`__init__` boilerplate;
- file moves/splits inside the same directory do not change public paths;
- declarations across files share module-private helpers;
- no file-order dependency;
- generated code can be placed in a generated file within the module without import ceremony;
- tools/agents have a straightforward filesystem-to-module map.

A file is an editing/storage unit, not a language namespace.

## 2. No executable module initialization

Go demonstrates that package initialization introduces semantic ordering across source files/packages and permits hidden work simply by importing a package. C++ static initialization has an even longer history of order/lifetime complexity.

Kero should retain its current better rule: imports/load do not execute arbitrary source code.

Allowed module-scope state should be either:

- `const` values fully evaluated by the deterministic compile-time system;
- immutable/static data whose initialization is a valid compile-time initializer;
- explicit low-level zero/static storage with a well-defined representation contract;
- an explicit `Lazy[T]`/once cell/runtime owner whose initialization happens when code visibly calls/uses that abstraction.

Disallow hidden constructor execution before `main` merely because a module was linked/imported.

For embedded/kernel programs, startup routines can explicitly initialize required subsystems in a controlled order.

## 3. Static destructors

Because Kero has no hidden runtime module initialization, it should likewise avoid an implicit global destructor-order system for arbitrary runtime-constructed module globals.

Compile-time/static data requiring no destruction is straightforward.

Runtime resources are owned by an explicit application/runtime object or an explicitly initialized global owner whose shutdown policy is visible.

Process-lifetime objects intentionally never requiring normal destruction can exist only under a defined static/immortal contract rather than by relying on arbitrary safe `forget`.

Exact static-storage APIs remain part of the systems-profile design.

## 4. Import graph is acyclic

Module A cannot import B if B transitively imports A.

Reasons:

- deterministic dependency graph;
- parallel/incremental compilation;
- simpler initialization/type-check ordering;
- clearer architecture;
- easier agent/tool graph traversal;
- avoids partially initialized/partially elaborated module interfaces.

Mutually recursive declarations that genuinely belong together can live in the same logical directory-module, whose files are checked as one declaration unit.

If large workloads demonstrate that package/module DAGs force pathological mega-modules, revisit with explicit interface/signature modules rather than admitting unrestricted cycles.

## 5. Explicit import roots

Import resolution must never be “try local, then stdlib, then dependency, then environment path.”

There are three semantic roots:

1. standard library/toolchain packages;
2. the current package;
3. manifest-declared dependency aliases.

Standard library is explicit:

```text
import std.fs
from std.net.http import Server
```

This is preferable to reserving every convenient bare module name (`fs`, `net`, `json`) against the ecosystem or creating shadowing rules.

Current-package root exact spelling remains open, e.g. conceptually:

```text
from package.parser import parse
```

External dependency aliases come from the manifest:

```toml
[dependencies]
json = { package = "some.registry/json", version = "..." }
```

```text
from json.parse import Document
```

The source name `json` is the local dependency alias, not a global registry lookup.

## 6. No ambient filesystem/package search

The compiler resolves modules only from the selected package graph/source roots.

Do not use:

- current working directory search beyond the project/package root contract;
- `PYTHONPATH`-style host path variables;
- implicit network fetch during import;
- arbitrary compiler install directories selected by environment without build metadata;
- registry name lookup from source text.

Dependency acquisition/resolution occurs before hermetic compilation as specified by the toolchain-security design.

## 7. Explicit symbol imports; no wildcard import

Support module-qualified imports and explicit symbol imports:

```text
import std.math
from std.math import sin, cos
```

Reject wildcard/dot forms:

```text
from std.math import *
```

Reasons:

- adding a public symbol to a dependency cannot silently create a local name collision;
- source tells reviewers/tools where unqualified names come from;
- formatter/refactoring/import-organizer behavior is deterministic;
- agent generation has a finite import repair target;
- name lookup does not depend on dependency version's full exported namespace.

Import aliases are useful and deterministic:

```text
import long.package.name as short
from lib import VeryLongType as T
```

Exact alias syntax can follow the final grammar.

## 8. Visibility levels

The mature language should support semantically:

### Module-private

Default. Visible throughout all files in the same directory-module.

### Package-private

Visible to modules in the same package but not downstream packages.

This earns a place for large packages: otherwise common internal shared types/helpers must either be duplicated/moved into a mega-module or unnecessarily become public compatibility surface.

Exact syntax candidates include:

```text
package fn helper(...)
pub(package) fn helper(...)
```

Do not freeze spelling yet.

### Public

Explicit `pub`, visible to downstream packages and included in public API metadata.

Do not add arbitrary “friend module” visibility initially. Module + package + public covers the useful architectural levels without a path-expression privacy language.

## 9. File-private visibility is unnecessary initially

Because files in one directory intentionally form one module, file-private declarations would partially undermine the model.

If a helper must be isolated strongly, place it in a submodule or structure code around nominal private members.

Tools can still identify unused/cross-file internal declarations without making file boundaries semantic.

## 10. Explicit re-export

A package may intentionally expose a dependency/module symbol under its own API.

Conceptual syntax:

```text
pub from dependency.types import Id
```

or equivalent.

A re-export:

- is listed in the exporting package's public API fingerprint;
- marks the dependency/type as public dependency surface;
- has one canonical exported path chosen by the package;
- does not cause every public item in the dependency to leak automatically.

Wildcard re-export is rejected initially for the same evolution/collision reasons as wildcard import.

## 11. Private versus public dependencies

Dependencies are **private by default**.

A private dependency is an implementation detail. Its update can be non-breaking when the package's own public contract remains unchanged.

A dependency becomes public when, for example:

- a public function parameter/result names its type;
- a public struct/enum field exposes its type;
- a public protocol requirement/bound/associated-type equality references it;
- the package re-exports its declarations;
- a public conformance semantically requires downstream callers to name that dependency's protocol/type.

The manifest/API checker should require/verify public-dependency classification rather than relying solely on user memory.

Rust is only stabilizing public/private dependency support after years of ecosystem experience; Kero can make this metadata fundamental before package compatibility freezes.

## 12. Public dependency version changes

Changing a public dependency can change nominal type identity even if source field/function spelling in the wrapper package is unchanged.

Therefore compatibility tooling treats changes to public dependency identity/version/configuration as potentially breaking and compares the reachable public type/protocol interface.

Do not blindly equate SemVer ranges with Kero type compatibility. SemVer is a resolver/publisher promise; Kero's interface metadata provides the structural/nominal facts used by tooling.

## 13. Multiple package versions can coexist

Dependency resolution may select multiple semver-incompatible versions/configurations of one upstream package when necessary.

They are distinct package instances:

```text
foo_v1.Id != foo_v2.Id
```

unless the resolver proves the imports actually refer to the identical package instance identity.

Source uses dependency aliases to disambiguate:

```toml
foo_old = { package = "foo", version = "1" }
foo_new = { package = "foo", version = "2" }
```

This is preferable to forcing a global single-version rule that makes unrelated dependency subgraphs impossible to compose.

At a public API boundary, exporting two incompatible identities is permitted but visible and usually undesirable; tooling warns/documentation makes it clear.

## 14. Package instance identity

A resolved package instance identity includes at least:

- immutable package source/revision/content identity;
- selected semantic package configuration/features;
- Kero language profile/edition needed to interpret its source/interface;
- provider/backend-facing configuration that changes public types or semantics;
- public dependency identities as required by the interface fingerprint.

Target may also affect an interface when the package intentionally exposes target-conditional API/layout. Such APIs should be explicit and compatibility tooling compares per target/profile.

Build-only optimization flags that do not alter source semantics/public ABI do not create new nominal source type identity.

## 15. Configuration/features do not silently union

Cargo-style feature unification can cause one consumer's request to change the compiled dependency seen by another consumer.

Kero should instead treat semantic configuration as package-instance identity.

If two graph edges request incompatible configurations:

- build distinct instances when the package/API model permits it; or
- diagnose an identity/link/resource conflict.

A package may explicitly declare a feature/configuration as purely additive and safe to unify, but unification is opt-in metadata rather than a universal resolver law.

This is particularly important for features changing:

- public API;
- allocator/runtime strategy;
- synchronization;
- numeric semantics;
- FFI/provider ABI;
- serialization/layout.

## 16. Source type identity follows package identity

A nominal type is identified conceptually by:

```text
(package instance identity, module path, declaration identity)
```

not merely by textual name.

Thus two `foo.Id` types from different resolved package instances are distinct even when their source definitions happen to be structurally identical.

Explicit conversion/adapters can bridge versions when meaningful.

This preserves coherence and avoids accidental ABI/ownership mixing.

## 17. Protocol conformance coherence and imports

Importing a module does not contextually select protocol implementations.

A conformance's legality/identity follows the global coherence/orphan rules in `abstraction-and-evolution.md`.

There is no Haskell-style local instance environment where two modules can interpret the same `(Protocol, Type)` pair differently.

Therefore import order or adding an unrelated import cannot change method/operation semantics.

## 18. Extension methods and lookup

Inherent methods/extensions owned by the nominal type's package are part of that type's API.

Third-party packages should not be able to inject arbitrary methods into another type's universal dot-method lookup merely by being imported.

Third-party functionality uses:

- free functions in its own namespace;
- protocol conformances allowed by coherence rules;
- wrapper/newtype values;
- explicit extension namespace mechanisms only if later proven necessary.

This prevents import-dependent method ambiguity.

## 19. Prelude

Kero should have a deliberately small, versioned language/standard prelude for universally fundamental names such as core scalar types, `Result`, `Optional`, and essential protocols/constructors.

The prelude is not equivalent to `import std.*` and should not grow into hundreds of ambient APIs.

Everything else is imported explicitly.

Prelude contents are part of the language/profile interface and compatibility tooling, so adding a name must consider collisions with existing source declarations.

A future edition can migrate prelude changes with tooling if necessary.

## 20. Conditional compilation

Platform-dependent source is unavoidable for systems work, but conditional compilation should remain declaration/module oriented and machine-readable rather than arbitrary textual preprocessing.

Required principles:

- conditions use target/profile/capability facts known to the build graph;
- inactive code is still parsed where feasible for tooling, though semantic checking can be conditional;
- public target-conditional APIs are represented in interface metadata;
- conditions cannot inspect arbitrary host environment variables unless declared build inputs;
- no C preprocessor-style token macro phase.

Exact `@cfg`/`when` syntax remains open.

Prefer provider modules/target-specific source files selected by the manifest when that keeps ordinary source cleaner.

## 21. Generated code/modules

Generated Kero source is a declared build output with explicit generator inputs.

It can participate in a directory-module, but tooling records generated origin/source maps and format/version metadata.

Generated declarations obey the same namespace/coherence rules as handwritten declarations.

Do not grant generated code extra private/compiler privileges merely because it came from a macro/binding generator.

## 22. Tests

Tests can live alongside module source and access module-private declarations as part of the same module test build.

Integration tests that should exercise only public/package API live in a distinct test package/module context.

Exact test syntax/layout is tooling design, but privacy behavior should be intentional rather than depending on file naming hacks.

## 23. Package manifests and lockfiles

Manifest describes source intent:

- package name/version/edition/profile;
- dependency aliases/version requirements;
- public/private dependency intent;
- semantic package configuration;
- targets/providers/build actions;
- exported binaries/libraries.

Lockfile records selected immutable instances/content hashes/configuration graph.

Source import resolution consumes that graph; it does not perform registry resolution itself.

Hermetic build behavior follows `toolchain-metaprogramming-security.md`.

## 24. API/interface fingerprints

Public interface metadata includes at least:

- package instance/public dependency identity;
- public module paths/names;
- nominal declarations;
- generic/protocol requirements/associated types;
- ownership/access/dependency contracts;
- error types;
- explicit operational guarantees;
- open/non-exhaustive status;
- stable layout/ABI only when explicitly promised;
- re-exports.

Implementation-only inferred facts remain available to tooling without automatically becoming compatibility contracts unless exposed as a guarantee/caller obligation.

## 25. Editions and module semantics

A package states its language edition/profile.

Different supported editions can interoperate through versioned typed Kero interfaces.

Do not make the edition part of an import spelling or global ecosystem namespace. It is interpretation metadata for the package instance.

Compiler upgrades never silently reinterpret source under a new edition.

## 26. Why avoid package init even though Go uses it successfully

Go shows that an import DAG can make package initialization deterministic, but its spec still needs detailed rules for source-file initialization order, dependencies, and `init` functions.

Kero can keep the useful DAG while removing that entire runtime semantic dimension.

Libraries should expose explicit constructors/startup functions instead of causing I/O/thread creation/global registration as a side effect of import.

This also improves:

- tests;
- agent reasoning;
- kernel/freestanding startup;
- reproducible execution;
- plugin sandboxing;
- control over process shutdown/destruction.

## Open surface questions

Leave these open until syntax/tooling corpus work:

1. current-package root spelling (`package`, `root`, package alias, etc.);
2. package-private visibility spelling;
3. exact public re-export syntax;
4. manifest format/name (`kero.toml` is provisional);
5. conditional compilation syntax/file-selection convention;
6. whether std packages can be locally aliased simply with normal import alias syntax;
7. exact rules for duplicate package instances that export native singleton/link symbols.

The import/package identity semantics do not depend on these spellings.

## Acceptance tests

Require:

1. large package split across many files with no file-order dependence;
2. module import cycle diagnostics with shortest cycle path;
3. no code execution merely from importing a module;
4. explicit lazy/runtime initialization with deterministic shutdown;
5. local dependency named `fs` coexisting unambiguously with `std.fs`;
6. package-private shared implementation API not exposed downstream;
7. explicit public re-export compatibility tracking;
8. private dependency update with unchanged public interface classified non-breaking;
9. public dependency major-version change classified appropriately;
10. two incompatible dependency versions coexisting with distinct nominal types;
11. configuration variants building as distinct package instances;
12. opt-in additive configuration unification test;
13. target-conditional implementation with stable target-independent public API;
14. no import-order change to protocol conformance/method lookup;
15. generated binding source obeying ordinary namespace/privacy/coherence;
16. lockfile/content hash reproducing identical package graph without network during compilation.
