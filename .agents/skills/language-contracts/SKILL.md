---
name: language-contracts
description: Use when designing or reviewing Vero syntax, semantics, or standard APIs. For a settled contract use compiler-implementation.
---

# Evaluate a language change

Read the affected [spec](../../../docs/spec/README.md) or
[API](../../../docs/stdlib/README.md). Compiler acceptance isn't the contract.
In `~/github/nijaru/knowledge/projects/vero/`, use `constraints.md` and
`design/constitution.md` for adopted principles. Follow `design/README.md`
to the relevant alternatives, not the whole study history. Keep sketches
in `design/` with `text` fences and label predicted behavior and costs.

1. Start with a concrete application edit. Write the desired caller before
   consulting current solutions. Compare the same edit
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
5. After adoption, update the owning contract, examples and expected
   outcomes together. Mark [intentional rejections](../../../tests/README.md#executable-documentation)
   with `vero,reject`. For unresolved alternatives record the discriminating
   case and missing evidence privately, not a second specification.

For independent review, give reviewers the same pinned program and contracts,
including uncommitted changes. Verify findings against the actual survivor
types and execution paths. A review vote or a passing example is not proof.
Use [compiler-implementation](../compiler-implementation/SKILL.md) to qualify
the selected behavior.
