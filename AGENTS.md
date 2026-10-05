# Agent instructions

## Scope and design authority

- Kero owns its language/compiler direction in `docs/constitution.md` and
  development sequence in `docs/roadmap.md`. Read the relevant one when work
  changes semantics or priorities; do not load the entire corpus by default.
- The compiler and `general-v0` grammar/corpus labels are prototype evidence,
  not requirements to preserve. The old broad specifications and plans are
  superseded. Replace obsolete paths rather than adding compatibility layers.
- CPU-first means one real file parser/indexer through one checked semantic
  program and native execution. Do not widen the milestone to self-hosting,
  providers, package infrastructure, concurrency, FFI, hardware, or proof tools.
- Design ownership, views, mutation, typed errors, cleanup, and numeric rules
  together for the supported subset. Preserve the target/runtime boundaries
  described in the constitution; do not implement speculative platform machinery.
- Mojo interop, the compiler host, and the current KIR wire format are not
  commitments. A clean-sheet implementation is permitted; reuse must fit the
  supported contract.
- Sibling projects are workload evidence, not migration targets or dependencies.
  No Kero feature should require rewriting them.

## Verification

- `pixi run build` builds the retained Mojo prototype.
- `pixi run check` runs its CPU gates; `docs/conformance.md` explains their
  limits. Use the locked environment rather than global Mojo.
- On macOS with a newer incompatible SDK, pass `SDKROOT` for an installed
  compatible SDK as described in `README.md`.
- Keep prototype guarantees and checks distinct from redesign acceptance.
  Report unsupported routes and unrun target/hardware checks explicitly.

## Information ownership

Public contracts and concrete user/developer documentation belong here.
Private project intent and cross-project research belong in the external
knowledge repository under `projects/kero/`; historical agent-context records
are evidence, not current plans. Do not add an `ai/` tree or session notes
to this repository.
