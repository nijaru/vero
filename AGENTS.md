# Working in Vero

Vero is experimental and unreleased. Work on `main` and preserve concurrent changes.

- For open-ended work, continue the first unfinished [milestone](docs/roadmap.md#current-priorities).
  The active [redesign](docs/design/README.md) starts from complete programs.
  Current semantics are evidence, not requirements for candidates. Keep
  sketches separate from the specification and compiler until approval.
- Judge changes in a complete application and a realistic edit across modules.
  Readers and coding agents should be able to predict ownership, failure and
  cost from the interface. Check the resulting code, diagnostics and measured
  performance, not just the shortest spelling or fastest kernel.
- For unsettled design, use [language-contracts](.agents/skills/language-contracts/SKILL.md).
  Start with the [constitution](docs/constitution.md) and [owner map](docs/README.md).
  Challenge alternatives with the [cross-module soundness gates](docs/roadmap.md#language-design-review).
- For accepted behavior, use [compiler-implementation](.agents/skills/compiler-implementation/SKILL.md).
  Lower [one authoritative checked program](docs/spec/09-representation-and-tooling.md#one-authoritative-checked-program).
  Never rescan source for semantics or recheck specialized bodies.
- Until the first release, update callers with the design. Do not keep
  obsolete APIs or syntax for backward compatibility.
- Start with `python3 scripts/verify.py --quick` (no LLVM). Use the
  [test guide](tests/README.md#verify-a-checkout) to select native,
  sanitizer, differential and editor checks. Check [existing coverage](docs/roadmap.md#what-the-tests-cover)
  before adding examples or fixtures. Teach with examples; keep regressions
  and independent expectations in the owning suite.
- After documentation changes run `python3 tests/check_docs.py` and
  `python3 tests/check_doctests.py`. Distinguish specified behavior,
  tested support and unverified targets.
