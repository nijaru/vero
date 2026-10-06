# Agent instructions

## Scope and design authority

- Work on `main`. Temporary worker worktrees must be integrated and retired;
  do not leave alternate migration/design branches as active project state.
- Read `docs/constitution.md` when changing semantics and `docs/roadmap.md`
  when changing priorities. `docs/language.md` describes the implemented subset.
- Preserve one authoritative checked program. Resolve and type/access-check
  operations before native emission; do not add source scanners, interpreters,
  compatibility routes, or backend-failure fallbacks.
- CPU-first means the owned-data parser/indexer in `examples/records/`.
  Do not widen this milestone to self-hosting, package infrastructure, concurrency,
  FFI, hardware, or proof tools.
- Design ownership, views, mutation, typed errors, cleanup, and numeric rules
  together. Unsupported relationships must diagnose, not acquire hidden clones
  or tolerant readers.
- MLIR is the preferred planned backend, independent of Mojo. Native Rust
  emission is the current verified route, not a permanent backend commitment.
  A replacement must preserve the checked contract and execute the full current
  workload; do not introduce partial lowering or execution fallbacks.
- Sibling projects provide workload evidence, not migration targets or dependencies.

## Verification

- Run `cargo fmt --all -- --check`, `cargo test --locked --workspace`, and
  `cargo clippy --locked --workspace --all-targets -- -D warnings`.
- Use `cargo test --locked --workspace --release` for semantic/runtime changes.
  Native integration tests require `rustc` and the host linker; emitted programs
  are optimized in both test profiles.
- Exercise the actual CLI when changes affect module loading, arguments, native
  builds, or installation. `docs/conformance.md` describes evidence and gaps.
- Report unrun platform/hardware checks explicitly. Native runtime support is
  Unix-only; the exercised target is macOS arm64.

## Information ownership

Public contracts and concrete user/developer documentation belong here.
Private project intent and cross-project research belong in the external
knowledge repository under `projects/kero/`. The old Kero agent-context records,
task stores, and memory database are retired; do not recreate them or use their
plans as authority. Do not add an `ai/` tree or session notes.
