# Working in Vero

Vero is experimental and unreleased. Work on `main` and preserve concurrent changes.

- Keep `vero/` strictly public language documentation (`README.md`,
  `CONTRIBUTING.md`, `docs/{guide,spec,stdlib}/`, `examples/`). Keep private
  roadmaps, design audits, proposals, comparisons, and qualification ledgers in
  `~/github/nijaru/knowledge/projects/vero/`, and private workloads in
  `~/github/nijaru/vero-examples/`. Never add links to private paths in public
  Markdown.
- Judge changes in a complete application and a realistic edit across modules.
  Readers and coding agents should be able to predict ownership, failure, and
  cost from the interface. Check the resulting code, diagnostics, and measured
  performance—not just the shortest spelling or fastest kernel.
- For unsettled design, use [language-contracts](.agents/skills/language-contracts/SKILL.md)
  and consult `~/github/nijaru/knowledge/projects/vero/` (`roadmap.md`,
  `constraints.md`, `design/constitution.md`, `design/README.md`).
- For accepted behavior, use [compiler-implementation](.agents/skills/compiler-implementation/SKILL.md).
  Lower [one authoritative checked program](docs/spec/09-representation-and-tooling.md#one-authoritative-checked-program).
  Never rescan source for semantics or recheck specialized bodies.
- Until the first release, update callers with the design. Do not keep obsolete
  APIs or syntax for backward compatibility.
- Start with `python3 scripts/verify.py --quick` (no LLVM). Use the
  [test guide](tests/README.md#verify-a-checkout) to select native, sanitizer,
  differential, and editor checks. Teach with [examples](examples/README.md);
  keep contract fixtures in [tests/specimens](tests/specimens/README.md) and
  regressions in the owning suite.
- After documentation changes run `python3 tests/check_docs.py` and
  `python3 scripts/verify.py --doctests`. Distinguish specified behavior,
  tested support, and unverified targets.
