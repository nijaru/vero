# Agent instructions

## Authority and migration

- Work on main; preserve concurrent work and retire temporary worker worktrees.
- Use [docs/README.md](docs/README.md) to select references. For semantic work, read
  the constitution and affected core-design contracts; read the roadmap for sequencing.
- The chosen CPU-core language contract is the accepted baseline. The compiler is
  partially migrated. [docs/language.md](docs/language.md) describes actual support;
  core-design owns intended meaning. Compiler architecture/backend describe existing
  implementation, not constraints to preserve. Do not implement retired read/mut/take,
  unified nonowning read, no_copy, or private-body call privileges from old records.
- Source migration is semantic, not token replacement. Update checking, lowering,
  diagnostics, standard APIs, examples, and current capability documentation together.
  No compatibility modes/aliases or partial execution fallback. Keep intermediate
  commits honest and runnable; do not claim a draft witness is compiler support.
- Accepted decisions remain revisable for a concrete counterexample, material cost,
  or ordinary composition failure. Trace the failure to its contract, API, or checker
  representation before narrowing semantics. Compare realistic whole-model alternatives;
  old tests/compiler convenience are not requirements. Distinguish safety invariants,
  deliberately staged facilities, and current implementation limitations. Do not
  declare universal optimality/soundness or restart broad redesign from preference.
- Treat repeated routine scaffolding, failed behavior-preserving refactors, and
  required checker-internals knowledge as language-UX signals to investigate early.
  Correct the API/checker or reconcile the design before stabilizing affected APIs;
  agent-generated boilerplate is not an excuse. Use concrete witnesses to separate
  necessary constraints from accidental friction; the constitution owns UX goals.
- CPU-first means the records parser/query plus bounded generic/lending/resource
  witnesses, not self-hosting, package infrastructure, hardware, or all sibling
  projects. This bounds delivery and qualification, not the cohesion of the chosen
  language baseline. Later boundary probes precede stabilization of their interfaces.
- Preserve one checked program and Rust frontend with MLIR/LLVM native lowering.
  Resolve ownership, references, initialization, numeric behavior, and cleanup before
  emission. Never reconstruct semantics by scanning source or rechecking specialized
  bodies. Runtime objects stay opaque across the current internal scalar boundary;
  representation changes need explicit contracts and measured qualification.

## Verification

- Use latest stable Rust, not older-Rust compatibility gates. Native tests need
  LLVM 23 via LLVM_BIN_DIR or PATH. Generated programs are optimized in both profiles.
- [docs/conformance.md](docs/conformance.md#required-commands) owns required commands.
  Semantic/runtime changes require debug and release tests and affected real CLI paths.
- src/runtime.rs is embedded standalone Rust, not a compiler module. Workspace fmt/
  Clippy do not replace its separate rustfmt and clippy-driver checks. tests/runtime.rs
  executes standalone allocator/I/O tests.
- [Design witnesses](docs/design-witnesses.md) specify combined outcomes and distinct
  failure risks, not a test quota or evidence of execution. Reuse valid coverage;
  new negative cases must reject for the intended reason, not unsupported syntax.
- Qualification names exact source and route. Report unrun tools/platforms and retain
  historical gaps; do not weaken assertions to qualify translated x86-64. Documentation
  changes do not advance native platform checkpoints or establish a soundness proof.

## Documentation and knowledge

- One owner per concern: constitution goals, core-design semantics, language current
  support, roadmap dependencies, conformance evidence, and design-witnesses scenarios.
  Keep README/example commands on the current compiler until migration, with the
  boundary explicit. Do not maintain a second capability list in session records.
- Reconcile affected sections in place rather than append a contradictory addendum.
  Git retains superseded decisions; do not recreate an archive/task/memory stack.
- Private rationale and otherwise-lost user intent live under projects/vero in
  nijaru/knowledge. Consult relevant research when needed and follow its AGENTS.md
  before writing. It is evidence, not another specification. Public docs must stand
  alone without private-record links. No release/publication/version bump is implied.
