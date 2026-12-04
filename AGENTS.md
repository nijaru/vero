# Working in Vero

- Work on `main` and preserve concurrent changes.
- Clean-Slate Vero is design-first. Finalize the contracts and sign off on
  the four [soundness gates](docs/roadmap.md#language-design-review) before
  resuming compiler implementation.
- Follow the [constitution](docs/constitution.md) and [owner map](docs/README.md).
  `docs/spec/` owns language rules, `docs/stdlib.md` owns standard APIs and
  costs, and `docs/specimens/` owns whole-program design evidence.
- Use [language-contracts](.agents/skills/language-contracts/SKILL.md) for design
  and [compiler-implementation](.agents/skills/compiler-implementation/SKILL.md)
  for implementation or qualification. Keep design, paused V1 behavior, and
  execution evidence distinct. Keep private working records out of the repo.
- Run `python3 tests/check_docs.py` for documentation changes and the relevant
  [conformance checks](docs/conformance.md#required-commands) for compiler work.
- Preserve [one authoritative checked program](docs/spec/09-representation-and-tooling.md#one-authoritative-checked-program)
  through lowering. Never rescan source for semantics or recheck specialized bodies.
