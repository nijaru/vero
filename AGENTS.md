# Working in Vero

- Work on `main` and preserve concurrent changes.
- Vero is unreleased and unstable. Preserve the [cross-module soundness
  gates](docs/roadmap.md#language-design-review) when revising contracts.
- Follow the [constitution](docs/constitution.md) and [owner map](docs/README.md).
  `docs/spec/` owns language rules, `docs/stdlib.md` owns standard APIs and
  costs, and `docs/specimens/` owns whole-program design evidence.
- For open-ended language work, start with a complete program and a realistic
  refactor. Use [language-contracts](.agents/skills/language-contracts/SKILL.md)
  to decide whether the friction calls for a simpler rule, a library change,
  or a compiler fix before choosing what to implement.
- Follow the [implementation and qualification guide](docs/roadmap.md#implementation-and-qualification)
  for compiler work. Distinguish specified behavior from tested support.
  Keep private working records out of the repo.
- Run `python3 tests/check_docs.py` for documentation changes. Verify compiler
  changes through the [specified tooling routes](docs/spec/09-representation-and-tooling.md#project-and-target-selection)
  and the [test suites](tests/README.md).
- Preserve [one authoritative checked program](docs/spec/09-representation-and-tooling.md#one-authoritative-checked-program)
  through lowering. Never rescan source for semantics or recheck specialized bodies.
