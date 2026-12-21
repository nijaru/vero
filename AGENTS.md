# Working in Vero

Vero is experimental and unreleased. Work on `main` and preserve concurrent changes.

- For open-ended work, follow the [active sprint](docs/roadmap.md#active-sprint--days).
  The [design overview](docs/design/README.md) distinguishes the adopted
  baseline from proposals. Keep alternatives in `docs/design/` until
  adopted. Current behavior is evidence, not a constraint on alternatives.
- Judge changes in a complete application and a realistic edit across modules.
  Readers and coding agents should be able to predict ownership, failure and
  cost from the interface. Check the resulting code, diagnostics and measured
  performance, not just the shortest spelling or fastest kernel.
- For unsettled design, use [language-contracts](.agents/skills/language-contracts/SKILL.md).
  Check the [constitution](docs/constitution.md) and [contract owners](docs/README.md).
- For accepted behavior, use [compiler-implementation](.agents/skills/compiler-implementation/SKILL.md).
  Lower [one authoritative checked program](docs/spec/09-representation-and-tooling.md#one-authoritative-checked-program).
  Never rescan source for semantics or recheck specialized bodies.
- Until the first release, update callers with the design. Do not keep
  obsolete APIs or syntax for backward compatibility.
- Start with `python3 scripts/verify.py --quick` (no LLVM). Use the
  [test guide](tests/README.md#verify-a-checkout) to select native,
  sanitizer, differential and editor checks. Check [existing coverage](docs/qualification.md#what-the-tests-cover)
  before adding examples or fixtures. Teach with examples; keep regressions
  and independent expectations in the owning suite.
- After documentation changes run `python3 tests/check_docs.py` and
  `python3 scripts/verify.py --doctests`. Distinguish specified behavior,
  tested support and unverified targets.
