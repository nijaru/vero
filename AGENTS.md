# Working in Vero

Vero is experimental and unreleased. Work on `main` and preserve concurrent changes.

- For open-ended work, continue the first unfinished [milestone](docs/roadmap.md#current-priorities).
  A passing case is evidence, not completion of the milestone.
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
- Until the first release, update callers with the design. Do not keep
  obsolete APIs or syntax for backward compatibility.
- Before adding an example or fixture, check the [test guide](tests/README.md)
  for existing coverage. Teach with examples; put regression cases and
  independent expected results in the owning suite.
- Follow the [test guide](tests/README.md). Start with `python3 scripts/verify.py --quick`
  (no LLVM). Run the full script without flags on macOS arm64 and with
  `--linux --arch amd64` for Linux x86-64. Use `--sanitizers` for ownership,
  runtime or FFI changes and `--suite differential_prop` for lowering or formatting.
- After documentation changes run `python3 tests/check_docs.py` for links and
  `python3 tests/check_doctests.py` for complete Vero examples. Distinguish
  specified behavior, tested support and unverified targets.
