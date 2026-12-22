---
name: language-contracts
description: Use when designing or reviewing Vero syntax, semantics, or standard APIs. For a settled contract use compiler-implementation.
---

# Evaluate a language change

Read the [specification](../../../docs/spec/README.md),
[standard library](../../../docs/stdlib/README.md), and private design records in
`~/github/nijaru/knowledge/projects/vero/` (`design/constitution.md`,
`roadmap.md`, `design/README.md`, `research/comparisons.md`). The specification
defines current semantics, not the current compiler's acceptance or a roadmap
entry.

Keep unsettled proposals and design sketches in
`~/github/nijaru/knowledge/projects/vero/design/` with `text` fences, labeling
predicted behavior and costs. Step 5's specification and caller migration
applies only after adoption.

1. Start with the application and change in the request or active sprint. Write
   the desired caller before consulting current solutions. Compare the same edit
   without the disputed mechanism. Use [existing specimens](../../../tests/specimens/README.md)
   as counterexamples, not assignments. Show what must still fail and why.
2. Compare idiomatic solutions using `~/github/nijaru/knowledge/projects/vero/research/comparisons.md`.
   For a broad review, start from the strengths of each model rather than
   translating Vero syntax. Check consequential claims against pinned primary
   sources or executable controls. Separate unsupported syntax, static
   rejection, runtime enforcement, and untested proposals.
3. Identify the source of friction: language rule, standard API, compiler,
   tooling, or missing evidence. Compare as if all candidates were equally well
   implemented. Count what callers must repeat and what readers must know after
   extraction. Compare equivalent work, including allocation and cleanup, and
   measure runtime or compiler latency when a cost claim affects the choice.
4. Trace both outcomes through public signatures: acquisition and evaluation
   order, retained backing and writes, the actual owner after refusal, retry
   state, and exactly-once cleanup. Check indirect calls when relevant. Require
   an interface-level reason for each right granted to another module.
5. Update the owning contract (`docs/spec/` or `docs/stdlib/`), examples, and
   expected outcomes together. Run `python3 tests/check_docs.py` for links and
   `python3 scripts/verify.py --doctests` for
   [executable examples](../../../tests/README.md#executable-documentation).
   Mark intentional rejections with `vero,reject`. State the trade-off and
   remaining qualification gap. For unresolved alternatives record the
   discriminating case in `knowledge/`, not a second specification.

For independent review, give reviewers the same pinned program and contracts,
including uncommitted changes. Verify findings against the actual survivor
types and execution paths. A review vote or a passing example is not proof.
Use [compiler-implementation](../compiler-implementation/SKILL.md) to qualify
the selected behavior.
