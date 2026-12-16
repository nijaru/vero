---
name: language-contracts
description: Use when designing or reviewing Vero syntax, semantics, or standard APIs. For a settled contract use compiler-implementation.
---

# Evaluate a language change

Read the [constitution](../../../docs/constitution.md), [contract owners](../../../docs/README.md)
and [review gates](../../../docs/roadmap.md#language-design-review). The specification
defines current semantics, not the current compiler's acceptance or a roadmap entry.

For the [redesign](../../../docs/design/README.md), write the desired caller
before consulting current solutions. Apply the same edit across the candidate
languages. Revise the candidate as a whole, not a checklist of specimens.
Compare a version without the disputed language mechanism. Explain rejected code,
cost and recovery as predictions. Keep candidates in `docs/design/` with
`text` fences. Step 5's specification and caller migration applies only after
adoption. Do not treat a sketch as authorization to change the compiler.

1. Pick a [complete program](../../../docs/specimens/README.md) and a change
   that could invalidate the design: extract a module, retain a result,
   replace storage, introduce a callback or recover from refusal. Write the
   caller before choosing a mechanism. Show which edit must still fail and why.
2. Compare idiomatic solutions using the [reference map](../../../docs/comparisons.md#select-reference-models).
   For a broad review, start from the strengths of each model rather than
   translating Vero syntax. Check consequential claims against pinned primary
   sources or executable controls. Separate unsupported syntax, static
   rejection, runtime enforcement and untested proposals.
3. Identify the source of friction: language rule, standard API, compiler,
   tooling or missing evidence. Prefer the smallest coherent fix. Count what
   callers must repeat and what readers must know after extraction. Compare
   equivalent work, including allocation and cleanup, and measure runtime or
   compiler latency when a cost claim affects the choice.
4. Trace both outcomes through public signatures: acquisition and evaluation
   order, retained backing and writes, the actual owner after refusal, retry
   state and exactly-once cleanup. Check indirect calls when relevant. Require
   an interface-level reason for each right granted to another module.
5. Update the owning contract, examples and expected outcomes together.
   Run `python3 tests/check_docs.py` for links and `python3 tests/check_doctests.py`
   for [executable examples](../../../tests/README.md#executable-documentation).
   Mark intentional rejections with `vero,reject`. State the trade-off and
   remaining qualification gap. For unresolved alternatives record the
   discriminating case, not a second specification.

For independent review, give reviewers the same pinned program and contracts,
including uncommitted changes. Verify findings against the actual survivor
types and execution paths. A review vote or a passing example is not proof.
Use [compiler-implementation](../compiler-implementation/SKILL.md) to qualify
the selected behavior.
