# Working in Vero

## Find the task's sources

- Work on main and preserve unrelated or concurrent changes.
- Start with [documentation routes and owners](docs/README.md). Accepted language
  contracts, current compiler support and execution evidence are different subjects.
- For language/API design or review, use
  [language-contracts](.agents/skills/language-contracts/SKILL.md).
- For implementation or qualification of a settled contract, use
  [compiler-implementation](.agents/skills/compiler-implementation/SKILL.md).
  During the [example-led baseline review](docs/roadmap.md#language-design-review),
  continue design work by default; do not start compiler delivery without explicit
  authorization. A mixed task settles the affected contract before implementing it.
- [Conformance](docs/conformance.md#required-commands) owns toolchain requirements
  and verification commands, including the separate embedded-runtime checks.

## Respect the boundaries

- Design priorities and delivery scope come from the [constitution](docs/constitution.md),
  not existing compiler limitations. Historical source/tests and reviewer proposals
  do not override the maintained contract. Reconcile an adopted change at its owner.
- Compiler work preserves one checked program through native lowering; do not recover
  semantics by rescanning source or rechecking specialized bodies. Follow the
  [checked-input boundary](docs/backend.md#one-checked-input).
- Organization-only changes preserve semantic outcomes. Resolve discovered contract
  conflicts explicitly rather than hiding a design change inside a move or cleanup.

## Keep information maintainable

- Follow the documentation owner map; link to a fact instead of maintaining another
  copy. Replace superseded material rather than adding parallel specifications,
  capability inventories, review archives or task logs.
- Keep this file to durable project constraints and navigation. Procedures belong in
  the relevant skill; versions, support status and research belong at their owners.
- Keep runnable guidance on the current compiler and label design-only specimens.
  Repository documentation must stand alone; personal/session records are not
  prerequisites for understanding the project.
