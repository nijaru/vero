# Working in Vero

Vero is experimental and unreleased. Work on `main`, preserve concurrent
changes and migrate callers with a changed contract. Don't keep a second
dialect or bump versions without a request.

## Start with the task

- **Resume or choose work.** In `~/github/nijaru/knowledge/projects/vero/`,
  read `constraints.md` and the review checkpoint in `roadmap.md`. The roadmap
  alone owns current status. Check the checkout against its recorded revisions.
- **Survey alternatives or evaluate a comparison.** Start with the question
  and `research/comparisons.md` in that private project. Distinguish an idea
  worth exploring from a working alternative. Prior trials aren't a shortlist.
- **Design or audit a rule or API.** Use [language-contracts](.agents/skills/language-contracts/SKILL.md).
  Start with a complete program and an edit across modules. Check the
  relevant decision and its assumptions. Close each material finding:
  adopt, reject, redesign or defer. A design decision doesn't authorize code.
- **Implement, debug or review.** Use [compiler-implementation](.agents/skills/compiler-implementation/SKILL.md)
  for settled behavior. The [spec](docs/spec/README.md) and [standard library](docs/stdlib/README.md)
  define the contract. Reproduce disagreements with a real caller before
  changing it. Lower [one checked program](docs/spec/09-representation-and-tooling.md#one-authoritative-checked-program);
  never rescan source for semantics or recheck specialized bodies.
- **Test an application or performance claim.** Start with a working caller.
  Check its output and failure behavior before timing equivalent work. Measure
  the edit separately from execution. See [benchmarks](tests/bench.py) and
  the trial instructions in `~/github/nijaru/vero-examples/AGENTS.md`.
- **Document or teach.** Keep [public docs](docs/README.md) standalone.
  Teach in [examples](examples/README.md), combine contracts in
  [specimens](tests/specimens/README.md), and keep regressions in the owning
  suite. Private plans, proposals, comparisons and qualification belong in
  knowledge, never in public docs or links.

## Verify changes

Run `python3 scripts/verify.py --quick` (no LLVM), then use the
[test matrix](tests/README.md#verify-a-checkout) for the affected paths.
For docs run `python3 tests/check_docs.py` and `python3 scripts/verify.py --doctests`.
For direct native builds [prepare the sysroot](CONTRIBUTING.md#prerequisites).
Run host and sanitizer builds sequentially when sharing a sysroot.
Check device ownership before [GPU qualification](tests/README.md#gpu-qualification);
report the actual backend, revision and untested targets.
