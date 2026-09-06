# Packages and Modules

## Core Philosophy

Kero uses a **Directory = Module** architecture (similar to Go).

**The Goal:** Eliminate `__init__.kero` or `mod.rs` boilerplate entirely, allow large modules to be split across multiple files without breaking public APIs, and provide predictable, file-system-based path resolution.

## Modules (Directories)

In Kero, **a directory is exactly one module**.
All `.kero` files inside a directory are automatically compiled together as if they were a single logical file.

You can freely split your code across as many files as you want within a directory. They implicitly share the same namespace and can access each other's private internal functions without needing to import them.

Top-level declaration order and file order do not affect name resolution or
initialization. Duplicate item names in one namespace are errors unless they are
valid non-overlapping protocol extensions. Modules contain declarations,
`const`/`static` definitions, and tests—not executable initialization
statements. Runtime setup begins in `main` or an explicitly called function.

### Import Syntax

Kero uses Python-style import syntax, but the compiler maps the dots `.` strictly to directory paths relative to the project root (or standard library).

```text
# Resolves to the 'stdlib/fs/' directory
import fs

# Resolves to the 'stdlib/net/http/' directory
import net.http

# Brings specific symbols from 'net.http' into the current scope
from net.http import Server, request
```

## Hosted provider ecosystem

Kero packages are user-facing Kero projects even when their implementation
uses the Mojo ecosystem. Portable packages should depend on Kero-facing
standard-library and provider APIs, not on unreviewed Mojo implementation
objects. General-v0 provider packages expose Kero-facing APIs. Later interop
or hardware profiles may expose explicit Mojo, C, numerical, or accelerator
facilities for callers that opt into those contracts.

The compiler and standard library may use provider implementations internally
without making Mojo a source-level prerequisite for ordinary Kero programs.
Provider boundaries are versioned build inputs, while Kero source meaning and
public API contracts remain Kero-owned. This permits Kero to participate in the
Mojo ecosystem in the way an independent language can participate in a host
runtime ecosystem, without making Mojo's semantics or package layout the Kero
language contract.

## Visibility

By default, all items are **private** to their module. Use `pub` to expose publicly.

```text
pub fn dot(a: List[F32], b: List[F32]) -> F32 {
    ...
}

fn helper() { # private to module
    ...
}

pub struct Point {
    pub x: F32  # fields must be explicitly public
    pub y: F32
}
```

The v0 visibility surface is intentionally limited to public and module-private
items:
- `pub` — visible to all modules
- (no modifier) — private to the module

Package-private visibility (`pub(package)`) is deferred until package identity,
workspace boundaries, and compatibility fingerprints have a complete normative
contract. It is not valid v0 syntax; use a private module helper or a public API
instead.

## Packages

A **Package** is a tree of modules distributed together. It is defined by the presence of a configuration manifest at its root, provisionally named `kero.toml`.

### Resolving Dependencies

When you import from an external package, the package name acts as the root namespace.

```text
# Resolves to the 'json' module inside the 'serde' package dependency
from serde.json import parse
```

### No Circular Imports

To guarantee fast compilation and enforce clean architectural layers, Kero strictly forbids circular imports between modules (directories). If Module A imports Module B, Module B cannot import Module A.

## Public API evolution

Kero treats public signatures as contracts, not merely names. A package's API
fingerprint includes the language profile, public item names, types, protocol
bounds, ownership conventions, declared errors, explicit dependency parameter
types, and guarantees such as `@no_alloc`. Must-use result obligations and
normalized default arguments are also fingerprinted. Later profiles extend the
fingerprint with their own concurrency, allocator, or FFI caller obligations. The full inferred effect summary remains in API
metadata for tooling, but implementation-only changes to that summary are not
source-compatibility changes unless they violate a declared guarantee or add a
new caller obligation. A compatibility checker may compare versioned compiler
interface metadata before publishing once package publication becomes an
active milestone; no dedicated v0 command is required.

Compatibility has two separate reports. Source compatibility covers Kero
callers and the contracts above. A later public-FFI profile may promise binary
compatibility for explicit exports and public C-layout types under one target
ABI; general-program v0 makes no such promise. Kero's native calling convention, generic instantiations, vtables, task
frames, and ordinary type layouts are toolchain-versioned implementation
details; packages rebuild from source or compatible IR. The tool must not label
a native-layout change as breaking a stable ABI Kero never promised.

Public enums are closed by default: adding a variant is a breaking release
because downstream `match` expressions may be exhaustive. A library that needs
to add cases compatibly declares its intent up front:

```text
@non_exhaustive
pub enum Event {
    Connected
    Disconnected
}
```

Outside the defining package, a match on `@non_exhaustive` enum requires a
catch-all arm. `@non_exhaustive pub struct` similarly prevents external brace
construction and `..base` updates, so future fields do not break callers;
publish a constructor or builder instead. The attribute does not make a type
open to downstream extension—coherence still applies.

`@non_exhaustive` cannot be combined with `@c_layout` or used to claim a stable
foreign layout: adding a variant or field necessarily changes that ABI unless
the foreign representation is an explicitly versioned opaque handle.

Adding a required protocol method, narrowing a public ownership/effect
contract, or changing a later-profile public C-layout type is breaking.
Inherent extensions are coherent only in the package that owns the nominal
type. Methods and free functions remain distinct, so adding an extension method
cannot change free-function resolution. Adding a method can still conflict with
another method candidate and compatibility reports classify that change.
Widening an internal implementation remains non-breaking.

## Language evolution

The package manifest declares its Kero language edition. An edition may change
grammar, defaults, or static diagnostics only when preserving the old meaning
would block a materially better rule. Dependencies compiled under different
supported editions interoperate through versioned typed module interfaces and
explicit public contracts; an edition is not a package ecosystem fork. Those
interfaces are Kero-owned even when their implementation maps directly into a
compatible Mojo compiler representation.

When Kero has multiple supported editions and real migration workloads, a
future syntax-aware migration tool must run compatibility checks, apply only
unambiguous edits, format the result, and leave ambiguous changes as
diagnostics. Exact public commands are deliberately deferred. A compiler never
silently assigns new semantics to a package because the toolchain was upgraded.
Backend adapter and target-profile versions are separate build inputs and
cannot select source language meaning.

## Standard Library Philosophy

Keep the core language small and let the official toolchain + stdlib carry more of the UX.

**Strong in:** collections, strings/unicode, files/io, processes,
serialization, math/statistics basics, testing utilities, and docs/examples
support. Async/channels are a later platform layer.

**Avoid bloating v1 with:** web frameworks, ORM-heavy design, giant ML framework surface, distributed magic by default.

The scope and delivery tiers are specified in
[Standard library scope](stdlib.md). The current list is a product boundary,
not a promise that every API is already designed or implemented.
