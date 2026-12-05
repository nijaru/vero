# Working in Vero

- Work on `main` and preserve concurrent changes.
- The Clean-Slate language design and all four cross-module
  [soundness gates](docs/roadmap.md#language-design-review) are signed off.
  The project is moving into Clean-Slate compiler and tooling architecture
  and implementation.
- Follow the [constitution](docs/constitution.md) and [owner map](docs/README.md).
  `docs/spec/` owns language rules, `docs/stdlib.md` owns standard APIs and
  costs, and `docs/specimens/` owns whole-program design evidence.
- Use [language-contracts](.agents/skills/language-contracts/SKILL.md) for design.
  Use the [Clean-Slate delivery sequence](docs/roadmap.md#clean-slate-vero-implementation-and-qualification)
  for implementation and qualification. Keep design, paused V1 behavior, and
  execution evidence distinct. Keep private working records out of the repo.
- Run `python3 tests/check_docs.py` for documentation changes. Qualify
  Clean-Slate compiler changes through the [specified tooling routes](docs/spec/09-representation-and-tooling.md#project-and-target-selection).
  The [V1 conformance checks](docs/conformance.md#required-commands) apply
  only to the paused prototype.
- Preserve [one authoritative checked program](docs/spec/09-representation-and-tooling.md#one-authoritative-checked-program)
  through lowering. Never rescan source for semantics or recheck specialized bodies.
