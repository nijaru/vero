# Agent instructions

## Scope and design authority

- Work on `main`. Temporary worker worktrees must be integrated and retired;
  do not leave alternate migration/design branches as active project state.
- Read `docs/constitution.md` and `docs/core-design.md` when changing semantics;
  read `docs/roadmap.md` when changing priorities. `docs/language.md` describes
  the implemented subset. Design combined contracts before compiler changes;
  do not implement unresolved semantics to discover their meaning.
- Preserve one authoritative checked program. Resolve and type/access-check
  operations before native emission; do not add source scanners, interpreters,
  compatibility routes, or backend-failure fallbacks.
- CPU-first means the owned-data parser/indexer in `examples/records/`.
  Do not widen this milestone to self-hosting, package infrastructure, concurrency,
  FFI, hardware, or proof tools.
- Design ownership, views, mutation, typed errors, cleanup, and numeric rules
  together. Unsupported relationships must diagnose, not acquire hidden clones
  or tolerant readers.
- MLIR/LLVM is the sole native lowering route. Keep the
  internal scalar runtime ABI explicit; Rust runtime objects are opaque to
  generated code. Do not add a partial backend or execution fallback.
- Sibling projects provide workload evidence, not migration targets or dependencies.

## Verification

- Use the latest stable Rust until Kero is self-hosted. Do not maintain or run
  older-Rust compatibility gates.
- Run `cargo fmt --all -- --check`, `cargo test --locked --workspace`, and
  `cargo clippy --locked --workspace --all-targets -- -D warnings`.
- Use `cargo test --locked --workspace --release` for semantic/runtime changes.
  Native integration tests require Rust and LLVM 23; set `LLVM_BIN_DIR` to its
  tool directory (or put it on `PATH`). Programs are optimized in both profiles.
- `src/runtime.rs` is embedded standalone source, not a compiler module. Also run
  `rustfmt --edition=2024 --check src/runtime.rs` and
  `clippy-driver --edition=2024 --test --emit=metadata src/runtime.rs -o /tmp/kero-runtime.rmeta -D warnings`.
  `tests/runtime.rs` executes its allocator and I/O tests in workspace gates.
- Exercise the actual CLI when changes affect module loading, arguments, native
  builds, or installation. `docs/conformance.md` describes evidence and gaps.
- Report unrun platform/hardware checks explicitly. Native runtime support is
  Unix-only; full gates pass on macOS arm64 and Debian 13 Linux arm64. Translated
  Linux x86-64 has an unresolved process-spawn environment failure; do not weaken
  missing-tool assertions to qualify it. See `docs/conformance.md`.

## Information ownership

Public contracts and concrete user/developer documentation belong here.
Private project intent and cross-project research belong in the external
knowledge repository under `projects/kero/`. The old Kero agent-context records,
task stores, and memory database are retired; do not recreate them or use their
plans as authority. Do not add an `ai/` tree or session notes.
