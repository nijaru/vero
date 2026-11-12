# Agent instructions

## Choose the workflow

- Work on main; preserve concurrent work and retire temporary worker worktrees.
- [docs/README.md](docs/README.md) maps documentation owners and reading routes.
  The accepted language and the partially migrated compiler are different subjects.
- For intended syntax, semantics, API contracts or design reviews, load
  [language-contracts](.agents/skills/language-contracts/SKILL.md).
- For implementation or qualification of accepted behavior, load
  [compiler-implementation](.agents/skills/compiler-implementation/SKILL.md).
  Mixed tasks use both: settle the affected contract before implementing it;
  independent accepted work need not wait.
- Reviewer reports, research and conversation proposals do not amend the contract.
  Reconcile an adopted change at its maintained owner, not in a parallel plan.

## Project boundaries

- CPU-first delivery means the records parser/query plus bounded generic, lending
  and resource witnesses, not self-hosting, packages, hardware or all sibling projects.
  Delivery scope does not narrow the cohesion of the accepted language.
- Do not restore retired read/mut/take modes, unified nonowning read, no_copy or
  private-body call privileges from historical documents, tests or source.
- Compiler migration preserves one checked program and the Rust frontend with
  MLIR/LLVM native lowering. Ownership, references, initialization, numerics and
  cleanup resolve before emission. Never reconstruct them by scanning source or
  rechecking specialized bodies.
  Runtime objects remain opaque across the current internal scalar boundary until
  an explicit representation change is contracted and measured.
- [Conformance](docs/conformance.md#required-commands) owns verification commands and
  source/route qualification. Use latest stable Rust and LLVM 23 for native work.
  Embedded `src/runtime.rs` needs its separate checks; workspace fmt/Clippy are not enough.
  Documentation changes do not advance platform checkpoints.

## Information ownership

- Constitution owns priorities; core-design owns intended semantics; witnesses own
  combined outcomes; comparisons own external evidence; roadmap owns dependencies
  and open evaluations; language owns current support; conformance owns qualification.
  Architecture/backend describe current machinery, not source contracts to preserve.
- Update affected sections in place. Keep runnable guidance on the current compiler
  and design-only specimens explicitly labeled. Do not create a second capability
  inventory, archive, task log or session-report stack.
- Repository documentation must stand alone. Keep personal workflow, private research
  and session state outside it; do not link public docs to private stores.
  Documentation alignment does not authorize publication, release or a version bump.
