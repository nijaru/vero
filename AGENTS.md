# Working in Vero

- Work on main and preserve unrelated or concurrent changes.
- Start with the [constitution](docs/constitution.md) and [documentation owner map](docs/README.md).
  Selected contracts, implemented behavior, and execution evidence are distinct.
- Use [language-contracts](.agents/skills/language-contracts/SKILL.md) for design and
  [compiler-implementation](.agents/skills/compiler-implementation/SKILL.md) for
  implementation or qualification. Run the relevant [conformance checks](docs/conformance.md#required-commands).
- Preserve [one checked program](docs/backend.md#one-checked-input) through native
  lowering; do not recover semantics by rescanning source or rechecking specialized bodies.
- Change contracts at their owner. Keep organization-only changes semantic-neutral,
  runnable guidance accurate, and private working records out of repository documentation.
