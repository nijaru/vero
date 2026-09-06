# Language Constitution

## Purpose

Kero is a readable, statically compiled systems language for software that
needs predictable cost, memory safety, deterministic cleanup, and a credible
path from ordinary CPU code to high-performance hardware.

Kero is workflow-neutral at the language boundary and must support three
first-class ways to work: human-only development, hybrid human and agent
development, and agent-led development. The source contract does not change
between them. Human-only users need a complete CLI, documentation, formatter,
checker, and test loop without an AI service. Hybrid users need reviewable
patches and explanations from the same semantic engine. Agent-led users need
canonical structure, explicit contracts, machine-readable diagnostics, and
repairable edits rather than an opaque machine-only surface.

Kero may optimize its long-term tooling for agents as important authors and
readers, but source must remain grokable by humans. Kero code must be
understandable in a terminal, code review, or generated diff; an IDE may
explain semantics but must not be the only place they are visible.

### Milestone terminology

The current `0.0.1` build is an unstable development snapshot, not a released
language contract. The roadmap's **general-program v0** is the first portable
source profile and usable product milestone: single-threaded, one supported CPU
target, and initially seed-compiler based. Its language surface is the
normative default in `docs/grammar.md` and `docs/spec/`.

Concurrency, dynamic dispatch, user-selectable allocation regions, source
capability injection, public FFI, hardware domains, and provider implementation
syntax are later design catalogs. Their documents do not add forms to the
general-program-v0 profile. Before the v0 release, incompatible changes are
expected when they remove accidental complexity or close a demonstrated
workload gap.

## The core bargain

Kero gives programmers:

- ownership safety without tracing GC or implicit reference counting;
- brace-delimited, expression-oriented source with one canonical formatter;
- typed ordinary failures instead of exceptions;
- deterministic destruction and explicit allocation boundaries; and
- narrow unsafe and provider boundaries.

In return, programs make ownership transfer, mutation, allocation, and failure
visible. Kero infers local facts, but it does not hide an ambiguous public
contract or material cost behind inference.

## Stable principles

### Readability and local reasoning

- Braces delimit blocks; a bare `{}` block is the anonymous scope. `Path {` assembles data. Indentation is formatter-owned style and never carries meaning.
- A function's final expression is its normal result; `return` exits early.
- One source line contains one statement. The formatter owns layout.
- `fn`, `mut`, `owned`, `consume`, and `unsafe` carry real semantic meaning
  and remain visible in plain source.
- Fields are private by default. Protocol conformance is coherent across
  packages, so imports never silently change method resolution.

### Ownership and cost

- Safe values are affine by default. Shared borrows are implicit at parameter
  boundaries; mutable borrows and ownership transfer are explicit.
- Kero v0 exposes no user-written lifetime or origin syntax. Public borrowed
  returns use simple, deterministic source anchors; richer hidden-provenance
  relations require an evidence-gated design revision.
- Local borrows end at last use on each control-flow path, with two-phase
  mutable-call activation, proven field/tuple disjointness, checked dynamic
  splitting, and lexical scope as the hard bound.
- Allocation is summarized by the compiler. `@no_alloc` is verified for checked
  code, not inferred from a superficial source scan.
- General-program v0 has one runtime allocation policy and no implicit source
  allocator or lexical allocation-region syntax. Owning constructors such as
  `List.from` make allocation visible; APIs that later need allocator identity
  must take an ordinary explicit value.
- `unsafe` and foreign contracts are narrow, named boundaries.
- Safe-language guarantees cover checked Kero code plus audited unsafe/foreign
  adapters; imported code does not become safe merely because its caller is
  safe.
- An `unsafe protocol` marks a contract whose invariant may require an author
  promise. Compiler-derived structural conformances remain safe; a
  non-derivable implementation uses `unsafe implement Protocol for Type` to
  make its cross-thread or representation promise explicit. Neither form
  disables ordinary checking.

### Failure, cleanup, and dependencies

- `Result`/`Optional` describe recoverable outcomes. `?` is explicit ordinary
  control flow, and conversions require a declared `From` relationship.
- `Result`, `Optional`, and fixed `@must_use` values cannot be silently
  discarded; `let _ =` is the explicit acknowledgement.
- Traps signal bugs and may abort without cleanup. Normal returns and typed
  errors run `defer` and `Drop`; general-program v0 has no exception or
  error-only cleanup mechanism.
- `Drop` and `defer` are synchronous, non-fallible operations. Cleanup that can
  fail or block is explicit ordinary control flow before scope exit.
- Filesystems, clocks, loggers, test doubles, and authority tokens are ordinary
  typed values. A function receives a dependency through an explicit parameter
  or calls a Kero standard-library API backed by the selected provider; there
  is no implicit `using`/`with` lookup in general-program v0.
- Provider shims translate host exceptions, panics, ABI status, and platform
  details before portable Kero code observes them. Portable Kero source has no
  `try`/`catch`, direct provider annotation, or backend optimization hint.

### Backend independence

Kero owns its syntax, static semantics, diagnostics, source maps, user-facing
APIs, and compatibility contracts. A Mojo/MLIR backend is a useful first route
to CPU SIMD and accelerators, not the definition of the language. Hardware-
specific features are layered only when their source contract can remain
portable and inspectable.

Kero is standalone as a user-facing language, not necessarily as an
implementation stack. Ordinary Kero users should be able to build projects
through the Kero toolchain without learning Mojo. Mojo, C, MLIR/LLVM, and
platform libraries may provide the implementation behind versioned Kero
adapters. Direct Mojo interop is explicit; it is not the portable Kero API.
Self-hosting and a Mojo-independent backend are later independence goals, not
requirements for a stable Kero core.

## Design posture

Kero prefers a small set of concepts that compose:

| Need | General-program-v0 mechanism |
|---|---|
| Value lifetime | ownership, borrowing, `Drop` |
| Mutation | `var` and explicit `mut` access |
| No-allocation proof | verified `@no_alloc` |
| Growable storage | explicit owning constructors such as `List.from` |
| Recoverable failure | `T!E` and `?` |
| Cleanup | `Drop` and unconditional `defer` |
| Replaceable dependency | ordinary typed parameter |
| Runtime service | Kero API behind a versioned provider adapter |
| Unsafe operation | narrow `unsafe` obligation |

Later concurrency, allocation, dynamic-dispatch, FFI, and hardware profiles
must reuse these concepts rather than replace their meaning. They enter the
portable language only after a workload, static contract, KIR representation,
diagnostic plan, and implementation-independent provider boundary agree.

## Tour

```text
struct Config {
    pub host: Str
    pub port: I32 = 8080
}

fn load_config(fs: FileSystem, path: Str) -> Config!ConfigError {
    let text = fs.read(path)?
    Ok(json.parse(text)?)
}

fn find_target(items: Span[Item]) -> I32? {
    for index in 0..items.len {
        if items[index].is_target {
            return Some(index)
        }
    }
    None
}

fn collect_names(records: Span[Record]) -> List[String] {
    var names = List[String].new()
    defer names.finish_build()
    for record in records {
        names.push(String.from(record.name))
    }
    names
}
```

## Influences, taken selectively

- **Rust:** affine ownership, explicit transfer, trait coherence, `Send`/`Sync`,
  and tooling discipline. Kero rejects lifetime syntax and unscoped async work.
- **Zig:** visible cost, explicit allocators, cleanup, and a compact toolchain.
  Kero retains stronger ownership checking, unconditional `defer`, and a
  smaller first-release allocation model.
- **Swift:** move-only values, structured concurrency, and future
  disconnection analysis. Kero does not import actor isolation or its inference
  complexity into v0.
- **Go:** direct tooling and cancellation trees. Kero keeps typed errors,
  ownership, and explicit typed dependency parameters instead of untyped
  context values.
- **Lisette:** a practical Rust-shaped language targeting Go; useful near-neighbor
  lessons for HM/ADTs, typed `Option`/`Result`, diagnostics, formatter/LSP, and
  generated interop. Kero does not adopt its GC/runtime assumptions or ownership
  model.
- **Gleam:** small coherent surface, explicit `Result` composition, and a
  focused language that benefits from a larger host ecosystem. Kero adopts the
  product lesson—Kero source and contracts should stand on their own while
  participating in Mojo's provider ecosystem—and adds systems-level ownership.
- **Elixir/Erlang:** supervision is valuable above a runtime boundary. Kero may
  eventually participate in a Mojo-based application/runtime ecosystem, but
  Mojo is not assumed to provide BEAM/OTP semantics; supervision is a later
  runtime/library layer, not a replacement for deterministic local resource
  management.
- **MLIR and GPU research:** progressive lowering and explicit hardware
  contracts. Kero defers kernel concepts until they improve real programs.

## Non-goals for general-program v0

- tracing GC, implicit reference-counting fallback, hidden copying, or
  contextual allocation from an array literal;
- user-written lifetimes or origins, implicit dependency/capability lookup,
  source allocator replacement, or ambiguous borrowed returns;
- `try`/`catch`, error-only cleanup, UFCS, `nobreak`, source `comptime` suites,
  user-visible allocation regions, or backend hints in portable source;
- async/tasks/channels, shared ownership, dynamic protocol values, public FFI,
  networking, SIMD/GPU kernels, or broad target profiles;
- macros that make source semantics unavailable to the formatter and tools;
- a public promise that any current backend feature defines Kero itself.

The full rules live in [Syntax](spec/syntax.md), [Memory](spec/memory.md),
[Errors, cleanup, and dependencies](spec/errors-and-effects.md),
[Concurrency](spec/concurrency.md), and [Hardware](spec/hardware.md).
