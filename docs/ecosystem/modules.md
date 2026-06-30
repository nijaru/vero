# Packages and Modules

## Core Philosophy

Kero uses a **Directory = Module** architecture (similar to Go). 

**The Goal:** Eliminate `__init__.kero` or `mod.rs` boilerplate entirely, allow large modules to be split across multiple files without breaking public APIs, and provide predictable, file-system-based path resolution.

## Modules (Directories)

In Kero, **a directory is exactly one module**. 
All `.kero` files inside a directory are automatically compiled together as if they were a single logical file.

You can freely split your code across as many files as you want within a directory. They implicitly share the same namespace and can access each other's private internal functions without needing to import them.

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

## Visibility

By default, all items are **private** to their module. Use `pub` to expose publicly.

```text
pub fn dot(a: List[F32], b: List[F32]) -> F32:
    ...

fn helper():  # private to module
    ...

pub struct Point:
    pub x: F32  # fields must be explicitly public
    pub y: F32
```

Visibility modifiers (provisional):
- `pub` — visible to all modules
- `pub(package)` — visible within the same package only
- (no modifier) — private to the module

```text
pub(package) fn internal_helper():  # visible within package, not externally
    ...
```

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

## Standard Library Philosophy

Keep the core language small and let the official toolchain + stdlib carry more of the UX.

**Strong in:** collections, strings/unicode, files/io, processes, async/channels, serialization, math/statistics basics, testing utilities, docs/examples support.

**Avoid bloating v1 with:** web frameworks, ORM-heavy design, giant ML framework surface, distributed magic by default.
