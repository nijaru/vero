# Kero documentation

This directory contains public documentation for the Kero language and toolchain.

## Authority

Documentation has deliberately different roles. When documents disagree, use this order:

1. `constitution.md` defines Kero's language identity and design constraints.
2. `spec/` and `grammar.md` define current source-language semantics and syntax.
3. `compiler-semantics.md` defines the Kero-owned compiler/KIR semantic boundary.
4. `backend.md` defines backend, provider, and interoperability contracts.
5. `conformance.md`, `gates.md`, and `release.md` define executable evidence and release claims.
6. `research/` records evidence, validation work, and unresolved questions; it is not normative unless a canonical document incorporates a result.
7. `design-review.md` is historical design-review material and must not override the current spec. It is expected to be decomposed or retired as the documentation is modularized.

The repository `README.md` is an entry point, not a language specification.

## Read by task

| Goal | Start with |
|---|---|
| Learn the language | repository `README.md`, `constitution.md`, `spec/syntax.md`, `examples/` |
| Check exact language behavior | relevant `spec/*` page, then `grammar.md` |
| Work on ownership or dependent values | `spec/memory.md`, relevant `research/*` |
| Work on errors/effects | `spec/errors-and-effects.md` |
| Work on concurrency | `spec/concurrency.md` |
| Work on compiler/KIR | `compiler-semantics.md`, then `backend.md` |
| Work on tooling/modules/stdlib | `ecosystem/` |
| Check current product/release claims | `conformance.md`, `gates.md`, `release.md` |
| Understand why a decision was explored | `research/` and historical `design-review.md` |

## Documentation direction

Kero is moving toward smaller, purpose-specific documentation rather than large mixed-purpose files. The intended long-term split is:

- **guide** — task-oriented teaching with executable examples;
- **reference** — compact normative language reference;
- **compiler** — KIR and implementation architecture;
- **tooling/stdlib** — user and contributor reference;
- **proposals** — durable public rationale for significant language/toolchain changes;
- **release/status** — time-sensitive implementation and compatibility claims.

Do not move files merely to match this layout. Split a document when doing so creates a clearer single owner for information and does not create a second semantic authority.

Planning notes, session handoffs, private cross-project priorities, journals, and exploratory design work belong in the private `agent-context` repository. Public research belongs here only when it is useful evidence for contributors or a candidate for a public proposal.

## Documentation invariants

- A language rule has one canonical owner.
- Historical rationale links to the current rule; it does not restate a competing version.
- Examples of accepted syntax should be parser/type-checker validated where practical.
- Time-sensitive implementation counts and stage notes should migrate out of the repository entry-point README as release/status documentation matures.
- Removed syntax must not remain in examples without being explicitly labeled historical or rejected.
