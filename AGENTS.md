# Working in Vero

Vero is experimental and unreleased. Work on `main`, preserve concurrent edits,
and migrate callers with a changed contract rather than keeping old spellings.

- Public language docs live in `README.md`, `CONTRIBUTING.md`, `docs/{guide,spec,stdlib}/`
  and `examples/`. Keep plans, proposals, audits, comparisons and qualification
  records in `~/github/nijaru/knowledge/projects/vero/`, private workloads in
  `~/github/nijaru/vero-examples/`. No private links in reader-facing docs.
- For an unsettled rule use [language-contracts](.agents/skills/language-contracts/SKILL.md).
  For accepted behavior use [compiler-implementation](.agents/skills/compiler-implementation/SKILL.md).
  Keep [one authoritative checked program](docs/spec/09-representation-and-tooling.md#one-authoritative-checked-program):
  never recover semantics by rescanning source or rechecking specialized bodies.
- Start with `python3 scripts/verify.py --quick` (no LLVM). Select further checks
  from the [test guide](tests/README.md#verify-a-checkout). Run full host and
  sanitizer verification sequentially when they share a sysroot.
- Teach in [examples](examples/README.md), combine contracts in
  [specimens](tests/specimens/README.md), and reduce defects to regressions in
  the owning suite. After doc changes run `python3 tests/check_docs.py` and
  `python3 scripts/verify.py --doctests`.
