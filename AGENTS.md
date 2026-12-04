# Working in Vero

- Work on `main` and preserve unrelated or concurrent changes.
- V2 is design-first. Finalize the [language spec](docs/spec/README.md),
  [standard library](docs/stdlib.md), and [specimens](docs/specimens/) before
  resuming compiler implementation. The [roadmap](docs/roadmap.md) sequences
  reviews and delivery. The [constitution](docs/constitution.md) governs trade-offs.
- Change contracts at their owner in the [documentation map](docs/README.md).
  Keep selected contracts, V1 prototype behavior, and execution evidence distinct.
  Keep private working records out of repository documentation.
- Use [language-contracts](.agents/skills/language-contracts/SKILL.md) for design and
  [compiler-implementation](.agents/skills/compiler-implementation/SKILL.md) for
  implementation or qualification. Run the relevant [conformance checks](docs/conformance.md#required-commands).
- Preserve [one authoritative checked program](docs/spec/09-representation-and-tooling.md#one-authoritative-checked-program)
  through native lowering. Never recover semantics by rescanning source or
  rechecking specialized bodies.
