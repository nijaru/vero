# Agent Instructions

## Project context

- The Kero repository owns the public language/compiler contracts: `docs/constitution.md`, `docs/spec/*`, `docs/grammar.md`, `docs/compiler-semantics.md`, `docs/backend.md`, `docs/roadmap.md`, conformance/release docs, and public `docs/research/*` validation work.
- New private research, decisions, and constraints belong in `~/github/nijaru/knowledge/projects/kero/`. Earlier coordination material remains historical evidence under `~/github/nijaru/agent-context/projects/github.com/nijaru/kero/ai/`; read the relevant file when that context matters.
- Private context must not redefine public language semantics. If they disagree, the Kero repository is authoritative.
- Do not create or commit an `ai/` directory here; this repository may be open-sourced.

## Current implementation posture

- `general-program-v0` and canonical KIR convergence remain the critical path.
- Do not widen the language for a sibling project or a single workload.
- Archon remains Rust; do not turn Kero work into an Archon migration.
- The kernel currently uses Mojo; Kero's kernel-readiness work is a later qualification track, not a dependency of kernel progress.
- Keep systems/freestanding, async/concurrency, FFI, hardware, and broader targets workload-gated unless current canonical docs explicitly move them onto the critical path.

## Loading discipline

- For normal compiler work, load only the relevant public contract plus private `brief.md`/`PLAN.md` if needed.
- Do not load private `journal.md`, old sprints/reviews, or the large historical decision log by default.
- If implementation evidence contradicts a public contract, surface the contradiction and update the owning document deliberately; do not silently create a second semantic path.
