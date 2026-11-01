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
- Evaluate design changes against the constitution using complete programs and
  realistic refactors, not isolated spellings or feature counts. Compare coherent
  alternatives across readability, composition, source/semantic complexity, runtime
  cost, and compiler cost. Do not infer blanket prohibitions from general UX goals.
  Before recommending a change, use the [reference map](comparisons/README.md#select-reference-models)
  and its contract review to select relevant countermodels across the existing
  corpus, not just languages named in the latest discussion. Follow the map's
  source/evidence boundaries; a permitted alternative is not evidence of its benefit.
- Accepted decisions remain revisable for a concrete counterexample, material cost,
  or ordinary composition failure. Trace the cause to the contract, API, or checker
  representation before narrowing semantics. A missing compiler feature is a support
  gap, not by itself a flaw in the intended language. Establish actual dependencies
  rather than infer them from the current representation. Old tests and checker
  convenience are not requirements; unsupported syntax is not an ownership counterexample.
- Verify proposed review findings against the full affected contracts and a concrete
  consequence before calling them contradictions or using them to choose work.
  Reviewer reports and research are evidence, not adopted decisions. Reconcile an
  accepted correction at its owner; do not claim universal optimality or soundness.
- Repeated scaffolding, failed behavior-preserving refactors, and required checker
  internals knowledge are UX signals. Investigate the API/checker or contract rather
  than normalize workarounds; generated boilerplate does not remove the human cost.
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
- Keep repository docs self-contained for public readers: contracts, usage,
  reproducible evidence, and necessary rationale belong here. Personal workflow,
  session records, private research, and publication authorization do not. Use shared
  knowledge-discovery rules when private intent or prior research matters; it is
  evidence, not another specification. Do not link public docs to private stores.
  Documentation alignment does not imply a release, publication, or version bump.
