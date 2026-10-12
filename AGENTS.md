# Agent instructions

## Scope and authority

- Work on `main`; integrate and retire temporary worker worktrees.
- Use [docs/README.md](docs/README.md) to select references for the task, not to
  load the entire documentation set. For semantic changes, read the constitution
  and affected combined contracts in the core design before compiler edits.
  Read the roadmap when changing priorities.
- In design reviews, treat accepted contracts as revisable baselines, not proof
  that restrictions are justified. A restriction needs a concrete safety, cost,
  or readability reason and comparison with ordinary safe composition; compiler
  convenience, existing tests, or another language's rule is not enough.
- Separate semantic invariants, scoped omissions, and compiler limitations. Keep
  current rejection in `docs/language.md`, intended behavior/review questions in
  `docs/core-design.md`, and migration dependencies in `docs/roadmap.md`. Do not
  promote a checker limitation into a language ban or implement unresolved
  semantics to discover their meaning. Review interacting contracts, not isolated
  syntax additions. State material trade-offs and unresolved choices rather than
  claiming a universally optimal or sound language from comparisons or tests.
- CPU-first means the owned-data parser/indexer in `examples/records/`, not
  self-hosting, packages, concurrency, FFI, hardware, or proof tools. Sibling
  projects supply workload evidence, not dependencies or migration targets.
- Preserve one authoritative checked program and MLIR/LLVM as the sole native
  lowering route. Resolve type/access/cleanup behavior before emission; never
  reconstruct it by scanning source, rechecking specialized source bodies, or
  adding an execution fallback. Rust runtime objects remain opaque to generated
  code; keep the scalar runtime boundary explicit.

## Verification

- Use latest stable Rust, not older-Rust compatibility gates. Native tests require
  LLVM 23 (`LLVM_BIN_DIR` or `PATH`); programs are optimized in both test profiles.
- [docs/conformance.md](docs/conformance.md#required-commands) owns required gates
  and CLI checks. Semantic/runtime changes require debug and release tests.
- `src/runtime.rs` is embedded standalone source, not a compiler module. Workspace
  formatting/Clippy do not replace its separate rustfmt and clippy-driver checks;
  `tests/runtime.rs` executes its allocator/I/O tests.
- Qualification applies to exact checked source and a named route. Report unrun
  routes; do not weaken missing-tool assertions for the translated x86-64 runner.
  Current platform checkpoints and gaps belong only in conformance.

## Documentation and knowledge

- `docs/language.md` owns implemented capability status; `docs/core-design.md`
  owns accepted contracts and explicit proposals. Draft syntax, checked-IR helpers,
  or an uncommitted test do not establish delivered support.
- Update affected user/developer guides when a contract changes. Link to the
  capability and verification owners instead of copying their status snapshots.
- Private research and otherwise-lost intent follow the global knowledge rules
  under `projects/vero/`; consult them when relevant, not before every task. They
  are evidence, not another language specification. Do not recreate retired Kero
  agent-context/task/memory stores or keep session notes in this repository.
