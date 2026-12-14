# Working in Vero

Work on `main` and preserve concurrent changes. Vero is experimental and
unreleased. Keep private plans and session records out of this repository.

- Judge changes in a complete application and a realistic edit across modules.
  Readers and coding agents should be able to predict ownership, failure and
  cost from the interface. Check the resulting code, diagnostics and measured
  performance, not just the shortest spelling or fastest kernel.
- For unsettled design, use [language-contracts](.agents/skills/language-contracts/SKILL.md).
  Start with the [constitution](docs/constitution.md) and [owner map](docs/README.md).
  Preserve the [cross-module soundness gates](docs/roadmap.md#language-design-review).
- For accepted behavior, use [compiler-implementation](.agents/skills/compiler-implementation/SKILL.md).
  Lower [one authoritative checked program](docs/spec/09-representation-and-tooling.md#one-authoritative-checked-program).
  Never rescan source for semantics or recheck specialized bodies.
- Follow the [test guide](tests/README.md). Run `python3 scripts/verify.py`
  on macOS arm64 and `python3 scripts/verify.py --linux --arch amd64` for
  Linux x86-64. Run `python3 tests/check_docs.py` after documentation changes.
  Distinguish specified behavior, tested support and unverified targets.
