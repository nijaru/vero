# Toolchain UX

## Findings

Confidence is high for the v0 direction. Go, Rust, and the current Astral Python
tools converge on a small set of useful properties even though their ecosystem
histories differ:

- Normal work starts from one project-level driver. Go routes common compiler,
  test, formatting, documentation, and analysis work through `go`. Cargo
  normalizes compiler invocation, dependency acquisition, and repeatable builds.
  uv manages the project, lockfile, environment, and execution workflow.
- A fast semantic check is distinct from artifact production. Cargo check omits
  final code generation and retains reusable metadata. Ruff and ty use check as
  the normal lint/type-analysis entry point.
- Formatting has one official implementation and a canonical default. Go makes
  gofmt part of the standard toolchain; Rust exposes rustfmt through Cargo; Ruff
  integrates formatting with its existing analysis tool rather than creating
  another project model.
- Editors use the same maintained analysis implementation as batch tooling.
  gopls is the official Go language server; Ruff and ty expose language servers
  from their existing tools. This reduces semantic disagreement between editor
  feedback and CI.
- Reproducibility is automatic on the ordinary path. Cargo owns the dependency
  graph and profiles. uv checks the project lock and environment before running
  commands and provides explicit locked/frozen modes for stricter automation.
- Structured machine output is an integration boundary, not a separate
  explanation product. Cargo provides versioned metadata and JSON build
  messages; language servers use LSP.
- Optimization is compiler work. Development/release profiles and standard
  emitted artifacts or profiler/debugger formats are established interfaces.
  Specialized explanations, visualizers, and source-rewriting workflows are
  justified only by repeated real use.

The convergence matters more than copying any tool exactly. Python benefits
from uv, Ruff, and ty partly because they repair historical fragmentation. Kero
does not need to create that fragmentation first. Rust's broad Cargo ecosystem
also shows the cost of committing to many profiles, features, extensions, and
adjacent tools before a language needs them.

## Options considered

- A broad batteries-included CLI was rejected for v0. Command names for
  publishing, tracing, environment diagnosis, snapshots, benchmarking, a REPL,
  and structural inspection create compatibility and implementation work
  without making the current language execute more programs.
- Separate check and lint commands were rejected for v0. Kero owns its type and
  ownership semantics, so correctness and conservative semantic warnings can
  share one compiler pass and one diagnostic model. Formatting remains a
  separate deterministic operation.
- An agent-specific inspection CLI was rejected as a default commitment.
  Stable diagnostics, JSON messages, LSP, source locations, internal
  conformance artifacts, and conventional emitted IR cover the demonstrated
  needs. A specialized public interface can be reconsidered only after a
  concrete workflow cannot be served by these standards.
- A uv-style explicit sync command was rejected for now. A compiled Kero
  project can consume its locked dependency graph during check/build/run/test.
  There is no separate environment state to synchronize unless the future
  package model proves otherwise.

## Applied

- The public unstable-preview center is `check`, `build`, `run`, `test`, `fmt`,
  and `version`.
- Core language semantics, canonical KIR, native lowering, and diagnostic
  correctness outrank package and editor convenience.
- Package creation and dependency mutation follow only after modules and the
  locked graph are useful. Documentation follows a stable public-API model.
- `kero check` owns conservative semantic diagnostics; there is no separate v0
  lint command.
- LSP uses the same semantic engine as batch checking, but richer editor work
  does not outrank unfinished language semantics.
- Compiler developers keep deterministic token/tree/elaboration/KIR/backend
  artifacts as test interfaces. Kero does not promise public facts, expansion,
  describe, trace, or lowering-explanation commands.
- Performance optimization is automatic. Future advanced inspection prefers
  conventional emitted IR/assembly, backend optimization remarks, and standard
  profiling/debugging tools.

## Open Questions

1. Which minimum module and dependency workflow is required by the first
   multi-package Kero program?
2. When does package-wide incremental checking materially outperform the
   current batch path?
3. Which editor features are needed to validate ownership diagnostics before
   rename/refactoring support is worth implementing?
4. Do real Kero tests eventually demonstrate a need for snapshots, property
   tests, or a dedicated benchmark harness?
5. Which compiler metadata must become a stable public format for external
   build systems or compatibility checking?

## Sources

- https://go.dev/doc/cmd
- https://go.dev/cmd/go/
- https://go.dev/gopls/
- https://doc.rust-lang.org/cargo/guide/why-cargo-exists.html
- https://doc.rust-lang.org/cargo/commands/cargo-check.html
- https://doc.rust-lang.org/cargo/reference/profiles.html
- https://doc.rust-lang.org/cargo/reference/external-tools.html
- https://rust-lang.github.io/rustfmt/
- https://rust-lang.github.io/rust-clippy/
- https://docs.astral.sh/uv/guides/projects/
- https://docs.astral.sh/uv/concepts/projects/sync/
- https://docs.astral.sh/ruff/linter/
- https://docs.astral.sh/ruff/formatter/
- https://docs.astral.sh/ruff/editors/
- https://docs.astral.sh/ty/type-checking/
- https://docs.astral.sh/ty/features/language-server/
