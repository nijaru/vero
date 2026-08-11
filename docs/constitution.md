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
v0 language contract. The roadmap's **general-program v0** is the first usable
product milestone: single-threaded, one supported target, and initially
seed-compiler based. Until that milestone is explicitly released, incompatible
semantic changes are expected when they remove accidental complexity or close
a real workload gap. The `v0` wording in the semantic constitution and the
eventual concurrency, hardware, and FFI specifications describes the broader
language core that Kero may grow into; those features are not prerequisites for
general-program v0.

## The core bargain

Kero gives programmers:

- ownership safety without tracing GC or implicit reference counting;
- indentation-first, expression-oriented source with one canonical formatter;
- typed ordinary failures instead of exceptions;
- scoped concurrency with deterministic teardown;
- explicit resource, unsafe, foreign, and hardware boundaries.

In return, programs make ownership transfer, mutation, suspension, and
capability requirements visible. Kero will infer local facts, but it will not
hide an ambiguous public contract behind inference.

## Stable principles

### Readability and local reasoning

- Colon plus indentation is the only block form; braces assemble data.
- A function's final expression is its normal result; `return` exits early.
- One source line contains one statement. The formatter owns layout.
- `fn`, `async`, `mut`, `owned`, `unsafe`, `using`, and `with` carry real
  semantic meaning and remain visible in plain source.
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
  splitting, and lexical-region/task boundaries as hard bounds.
- Regions are lexical allocation scopes. They run destructors, then release
  storage in bulk.
- Allocation is summarized by the compiler. `@no_alloc` is verified for checked
  code, not inferred from a superficial source scan.
- The active `alloc` provider is the one closed compiler-reserved implicit slot:
  its provenance flows through owning values and is visible in human-readable
  and machine-readable API/effect facts; other capabilities never become
  implicit by precedent.
- `unsafe` and foreign contracts are narrow, named boundaries.
- Safe-language guarantees cover checked Kero code plus audited unsafe/foreign
  adapters; imported code does not become safe merely because its caller is
  safe.
- An `unsafe protocol` marks a contract whose invariant may require an author
  promise. Compiler-derived structural conformances remain safe; a
  non-derivable implementation uses `unsafe extend` to make its cross-thread
  or representation promise explicit. Neither form disables ordinary
  checking.

### Failure and concurrency

- `Result`/`Optional` describe recoverable outcomes. `?` is explicit ordinary
  control flow, and conversions require a declared `From` relationship.
- `Result`, `Optional`, `Task`, and fixed `@must_use` values cannot be silently
  discarded; `let _ =` is the explicit acknowledgement.
- Traps signal bugs and may abort without cleanup. Normal error returns run
  `defer`, `errdefer`, and `Drop`.
- `async` denotes possible suspension, not a guarantee of parallel CPU work.
- `blocking` is a declared host-thread cost; `nosuspend:` is a local assertion
  that rejects suspension without claiming nonblocking execution.
- Generic `Callable*` callbacks are synchronous, nonblocking, and capability-free
  in v0; structured child starts use an explicit async callable family and keep
  a child's `blocking` effect visible on the enclosing callable.
- Lexical providers used by closures are explicit captures for ownership and
  source visibility. The compiler-injected `Cancellation` provider is the sole
  v0 exception.
- `Drop`, `defer`, and `errdefer` are synchronous and nonblocking; a blocking
  close is explicit ordinary control flow, never hidden in scope teardown.
- All safe child tasks are scoped. Cancellation is cooperative; a parent joins
  children before its scope exits.
- Cross-executor transfer is governed by `Send` and shared use by `Sync`.
  Channels transfer ownership; they do not smuggle borrows across scopes.
- Named capabilities are lexical dependencies, not implicit security authority;
  exclusive authority remains an explicit owned token.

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

| Need | Kero mechanism |
|---|---|
| Value lifetime | ownership, borrowing, `Drop` |
| Fast temporary allocation | lexical region |
| No allocation proof | verified `@no_alloc` |
| Recoverable failure | `T!E` and `?` |
| Resource provision | named lexical capability |
| I/O suspension | `async` / `await` |
| Child work | `TaskGroup[E]` |
| Cross-task transfer | `owned` + `Send` channel value |
| CPU vectors | later explicit `Simd[T, N]` |
| GPU work | later restricted kernel domain |

The language does not add a second mechanism when one of these already covers
the case. For example, capabilities do not replace ownership, task groups do
not pretend to be GPU kernels, and regions do not suppress resource cleanup.

## Tour

```text
struct Config:
    pub host: Str
    pub port: I32 = 8080

fn load_config(path: Str) blocking -> Config!ConfigError using fs: FileSystem:
    let text = fs.read(path)?
    Ok(json.parse(text)?)

fn serve(listener: Listener) async -> ()!ServerError using cancel: Cancellation:
    async with TaskGroup[ServerError]() as group:
        while true:
            cancel.check()?
            let connection = await listener.accept()?
            group.spawn(fn[owned connection, borrow cancel]() async -> ()!ServerError:
                await handle_connection(consume(connection))
            )

fn build_ast(source: Str):
    region scratch:
        let ast = parse(source)
        let ir = lower(ast)
        optimize(ir)
    # values drop; scratch storage is released
```

## Influences, taken selectively

- **Rust:** affine ownership, explicit transfer, trait coherence, `Send`/`Sync`,
  and tooling discipline. Kero rejects lifetime syntax and unscoped async work.
- **Zig:** visible cost, explicit allocators, `defer`/`errdefer`, and a compact
  toolchain. Kero retains stronger ownership checking and a named lexical
  allocator capability.
- **Swift:** move-only values, structured concurrency, and future
  disconnection analysis. Kero does not import actor isolation or its inference
  complexity into v0.
- **Go:** direct tooling and cancellation trees. Kero keeps typed errors,
  ownership, and lexical capability names instead of untyped context values.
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

## Non-goals for v0

- tracing GC, implicit reference-counting fallback, or hidden copying;
- user-written lifetimes or origins in v0, arbitrary implicit capability lookup,
  or ambiguous borrowed returns;
- detached safe tasks, actor runtimes, automatic parallelization, or a general
  effect-handler runtime;
- macros that make source semantics unavailable to the formatter and tools;
- a public promise that any current backend feature defines Kero itself.

The full rules live in [Syntax](spec/syntax.md), [Memory](spec/memory.md),
[Errors and capabilities](spec/errors-and-effects.md),
[Concurrency](spec/concurrency.md), and [Hardware](spec/hardware.md).
